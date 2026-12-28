//! TWiki block and inline grammar, ported from Pandoc 3.14's TWiki reader.
//!
//! The reference is a backtracking Parsec grammar, and its observable output
//! depends on Parsec's commit rule: an alternative is only tried when the
//! previous one failed *without consuming input*, and only `try` (here
//! [`Parser::attempt`]) rewinds. A failure therefore keeps its position, and
//! "consumed" is detected by comparing positions. This reproduces the
//! reference's recoveries (a list with an empty item falls back to a
//! paragraph) and its hard errors (`<b>` spanning a blank line).
use super::autolink;
use super::builder::{append, concat, trim};
use super::entities::{character_reference, from_entities};
use super::identifiers::Identifiers;
use crate::common::closing::{AddressFree, LastMarks, MarkPlaces};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, QuoteType, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use std::collections::{HashMap, HashSet};

/// Maximum nesting of blocks and inlines. Pandoc has no limit; this bound
/// keeps pathological input from exhausting the native stack and matches the
/// document model's default validation depth.
pub(super) const MAX_NESTING: usize = 512;

#[derive(Debug)]
pub(super) enum Fail {
    /// An ordinary parse failure; consumption is judged by position.
    Backtrack,
    /// Nesting exceeded [`MAX_NESTING`]; never recovered by alternatives.
    TooDeep,
}

type Res<T> = Result<T, Fail>;
type Inlines = Vec<Inline>;
/// A delimiter parser passed to `enclosed` content parsers.
type Delimiter<'a> = &'a dyn Fn(&mut Parser) -> Res<()>;

/// Try alternatives in order, Parsec style: stop at the first success or at
/// the first failure that consumed input.
macro_rules! alt {
    ($p:ident; $($parser:expr),+ $(,)?) => {{
        let start = $p.pos;
        let mut result = Err(Fail::Backtrack);
        $(
            if matches!(result, Err(Fail::Backtrack)) && $p.pos == start {
                result = $parser;
            }
        )+
        result
    }};
}

enum MacroAttribute {
    Content(String),
    Pair(String, String),
}

#[derive(Clone, Copy)]
enum Marker {
    Bullet,
    Ordered(char),
    Definition,
}

struct Snapshot {
    pos: usize,
    allow_links: bool,
    identifiers: usize,
}

pub(super) struct Parser {
    input: Vec<char>,
    pos: usize,
    allow_links: bool,
    smart: bool,
    quote: QuoteContext,
    identifiers: Identifiers,
    depth: usize,
    /// Identifies the current input buffer for [`Parser::list_memo`].
    input_id: usize,
    next_input_id: usize,
    /// Results of `list` keyed by (input, position, prefix, links allowed).
    /// A list item's lines are parsed once as look-ahead and then again for
    /// real at every nesting level, which is exponential in list depth
    /// without this memo. `list` touches no other parser state.
    list_memo: HashMap<ListKey, Option<(usize, Vec<Block>)>>,
    /// Results of `inline` keyed by (input, position, links allowed), with
    /// the end position. Nested `*`/`_`/`=` delimiters that never close make
    /// the reference grammar retry the same inline exponentially often;
    /// `inline` is a pure function of this key.
    inline_memo: HashMap<InlineKey, (usize, Option<Inlines>)>,
    address_free: AddressFree,
    /// For each input, where delimiters last close.
    closings: HashMap<usize, LastMarks>,
    marks: HashMap<usize, MarkPlaces>,
    /// Bars from which no table can be read, by (input, position, links
    /// allowed).
    unfinished_rows: HashSet<(usize, usize, bool)>,
}

type ListKey = (usize, usize, String, bool);
type InlineKey = (usize, usize, bool, QuoteContext);

/// The quotation being read; the same kind cannot open again inside it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum QuoteContext {
    None,
    Single,
    Double,
}

/// What can follow a mark that closes markup.
fn ends_markup(ch: char) -> bool {
    " \t\n.,!?:)|".contains(ch)
}

impl Parser {
    pub(super) fn new(text: &str, identifiers: Identifiers, smart: bool) -> Self {
        Self {
            input: text.chars().collect(),
            pos: 0,
            allow_links: true,
            smart,
            quote: QuoteContext::None,
            identifiers,
            depth: 0,
            input_id: 0,
            next_input_id: 1,
            list_memo: HashMap::new(),
            inline_memo: HashMap::new(),
            address_free: AddressFree::default(),
            closings: HashMap::new(),
            marks: HashMap::new(),
            unfinished_rows: HashSet::new(),
        }
    }

    /// `parseTWiki`: blocks, trailing whitespace, end of input.
    pub(super) fn document(&mut self) -> Result<Vec<Block>, Fail> {
        let blocks = self.many(Self::block)?;
        self.skip_unicode_spaces();
        if self.pos < self.input.len() {
            return Err(Fail::Backtrack);
        }
        Ok(blocks.into_iter().flatten().collect())
    }

    // ---- combinators -------------------------------------------------

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pos: self.pos,
            allow_links: self.allow_links,
            identifiers: self.identifiers.len(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.pos = snapshot.pos;
        self.allow_links = snapshot.allow_links;
        self.identifiers.truncate(snapshot.identifiers);
    }

    /// Parsec `try`.
    fn attempt<T>(&mut self, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let snapshot = self.snapshot();
        let result = parser(self);
        if matches!(result, Err(Fail::Backtrack)) {
            self.restore(snapshot);
        }
        result
    }

    fn look_ahead<T>(&mut self, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let snapshot = self.snapshot();
        let value = parser(self)?;
        self.restore(snapshot);
        Ok(value)
    }

    fn not_followed_by<T>(&mut self, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<()> {
        let snapshot = self.snapshot();
        let result = parser(self);
        self.restore(snapshot);
        match result {
            Ok(_) => Err(Fail::Backtrack),
            Err(Fail::Backtrack) => Ok(()),
            Err(Fail::TooDeep) => Err(Fail::TooDeep),
        }
    }

    fn option<T>(&mut self, default: T, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let start = self.pos;
        match parser(self) {
            Err(Fail::Backtrack) if self.pos == start => Ok(default),
            other => other,
        }
    }

    fn many<T>(&mut self, mut parser: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let mut out = Vec::new();
        loop {
            let start = self.pos;
            match parser(self) {
                Ok(value) => {
                    out.push(value);
                    if self.pos == start {
                        return Ok(out);
                    }
                }
                Err(Fail::Backtrack) if self.pos == start => return Ok(out),
                Err(error) => return Err(error),
            }
        }
    }

    fn many1<T>(&mut self, mut parser: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let first = parser(self)?;
        let mut out = vec![first];
        out.extend(self.many(parser)?);
        Ok(out)
    }

    fn many_till<T, U>(
        &mut self,
        mut parser: impl FnMut(&mut Self) -> Res<T>,
        mut end: impl FnMut(&mut Self) -> Res<U>,
    ) -> Res<Vec<T>> {
        let mut out = Vec::new();
        while !self.at_end_of_many(&mut end)? {
            out.push(parser(self)?);
        }
        Ok(out)
    }

    fn at_end_of_many<U>(&mut self, mut end: impl FnMut(&mut Self) -> Res<U>) -> Res<bool> {
        let start = self.pos;
        match end(self) {
            Ok(_) => Ok(true),
            Err(Fail::Backtrack) if self.pos == start => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// `many_till` for inlines. They are joined at once, since a list for
    /// each word takes several times the memory of the words.
    fn inlines_till<U>(
        &mut self,
        mut parser: impl FnMut(&mut Self) -> Res<Inlines>,
        mut end: impl FnMut(&mut Self) -> Res<U>,
    ) -> Res<Inlines> {
        let mut out = Vec::new();
        while !self.at_end_of_many(&mut end)? {
            append(&mut out, parser(self)?);
        }
        Ok(out)
    }

    fn inlines1_till<U>(
        &mut self,
        mut parser: impl FnMut(&mut Self) -> Res<Inlines>,
        mut end: impl FnMut(&mut Self) -> Res<U>,
    ) -> Res<Inlines> {
        self.not_followed_by(&mut end)?;
        let mut out = parser(self)?;
        while !self.at_end_of_many(&mut end)? {
            append(&mut out, parser(self)?);
        }
        Ok(out)
    }

    /// Pandoc's `many1Till`, which first checks `notFollowedBy' end`.
    fn many1_till<T, U>(
        &mut self,
        mut parser: impl FnMut(&mut Self) -> Res<T>,
        mut end: impl FnMut(&mut Self) -> Res<U>,
    ) -> Res<Vec<T>> {
        self.not_followed_by(&mut end)?;
        let first = parser(self)?;
        let mut out = vec![first];
        out.extend(self.many_till(parser, end)?);
        Ok(out)
    }

    /// `parseFromString'`: run `parser` over `text`, then restore the input.
    fn parse_from_string<T>(
        &mut self,
        text: &str,
        parser: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        let saved_input = std::mem::replace(&mut self.input, text.chars().collect());
        let saved_pos = std::mem::replace(&mut self.pos, 0);
        let saved_id = std::mem::replace(&mut self.input_id, self.next_input_id);
        self.next_input_id += 1;
        let result = parser(self);
        self.input = saved_input;
        self.pos = saved_pos;
        self.input_id = saved_id;
        result
    }

    fn enter(&mut self) -> Res<()> {
        if self.depth >= MAX_NESTING {
            return Err(Fail::TooDeep);
        }
        self.depth += 1;
        Ok(())
    }

    // ---- character primitives ----------------------------------------

    fn peek(&self) -> Option<char> {
        self.input.get(self.pos).copied()
    }

    fn eof(&self) -> Res<()> {
        if self.pos >= self.input.len() {
            Ok(())
        } else {
            Err(Fail::Backtrack)
        }
    }

    fn satisfy(&mut self, predicate: impl Fn(char) -> bool) -> Res<char> {
        match self.peek() {
            Some(ch) if predicate(ch) => {
                self.pos += 1;
                Ok(ch)
            }
            _ => Err(Fail::Backtrack),
        }
    }

    fn char_(&mut self, expected: char) -> Res<()> {
        self.satisfy(|ch| ch == expected).map(|_| ())
    }

    fn any_char(&mut self) -> Res<char> {
        self.satisfy(|_| true)
    }

    fn newline(&mut self) -> Res<()> {
        self.char_('\n')
    }

    /// Parsec `string`: a partial match fails *after* consuming input.
    fn string(&mut self, expected: &str) -> Res<()> {
        for ch in expected.chars() {
            self.char_(ch)?;
        }
        Ok(())
    }

    fn string_any_case(&mut self, expected: &str) -> Res<()> {
        for ch in expected.chars() {
            self.satisfy(|actual| actual.to_lowercase().eq(ch.to_lowercase()))?;
        }
        Ok(())
    }

    fn is_space_char(ch: char) -> bool {
        ch == ' ' || ch == '\t'
    }

    fn is_nonspace_char(ch: char) -> bool {
        !matches!(ch, ' ' | '\t' | '\n' | '\r')
    }

    fn skip_spaces(&mut self) -> usize {
        let start = self.pos;
        while self.peek().is_some_and(Self::is_space_char) {
            self.pos += 1;
        }
        self.pos - start
    }

    /// Parsec `spaces` (any Unicode white space, newlines included).
    fn skip_unicode_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn blankline(&mut self) -> Res<()> {
        self.attempt(|p| {
            p.skip_spaces();
            p.newline()
        })
    }

    fn skip_blanklines(&mut self) -> Res<()> {
        self.many(Self::blankline).map(|_| ())
    }

    /// `anyLine`: the rest of the line; fails where no newline follows.
    fn any_line(&mut self) -> Res<String> {
        let rest = self.input.get(self.pos..).unwrap_or_default();
        let newline = rest
            .iter()
            .position(|ch| *ch == '\n')
            .ok_or(Fail::Backtrack)?;
        let line: String = rest[..newline].iter().collect();
        self.pos += newline + 1;
        Ok(line)
    }

    /// `skipMany blankline >> skipSpaces >> eof`, rewinding on failure.
    fn end_of_content(&mut self) -> Res<()> {
        self.attempt(|p| {
            p.skip_blanklines()?;
            p.skip_spaces();
            p.eof()
        })
    }

    // ---- blocks ------------------------------------------------------

    fn block(&mut self) -> Res<Vec<Block>> {
        self.enter()?;
        let result = alt!(self;
            self.many1(Self::blankline).map(|_| Vec::new()),
            self.block_elements(),
            self.para(),
        );
        self.depth -= 1;
        let blocks = result?;
        self.skip_blanklines()?;
        Ok(blocks)
    }

    fn block_elements(&mut self) -> Res<Vec<Block>> {
        alt!(self;
            self.separator(),
            self.header(),
            self.verbatim(),
            self.literal(),
            self.list(""),
            self.table(),
            self.block_quote(),
            self.noautolink(),
        )
    }

    fn separator(&mut self) -> Res<Vec<Block>> {
        self.attempt(|p| {
            p.string("---")?;
            p.newline()?;
            Ok(vec![Block::HorizontalRule])
        })
    }

    fn header(&mut self) -> Res<Vec<Block>> {
        self.attempt(|p| {
            p.string("---")?;
            let level = p.many1(|p| p.char_('+'))?.len();
            if level > 6 {
                return Err(Fail::Backtrack);
            }
            let classes = p.option(Vec::new(), |p| {
                p.string("!!")?;
                Ok(vec!["unnumbered".to_owned()])
            })?;
            p.skip_spaces();
            let content = trim(p.inlines_till(Self::inline, Self::newline)?);
            let identifier = p.identifiers.register(&content);
            Ok(vec![Block::Header(
                level as i64,
                Attr {
                    identifier,
                    classes,
                    key_values: Vec::new(),
                },
                content,
            )])
        })
    }

    fn verbatim(&mut self) -> Res<Vec<Block>> {
        let (attr, content) = alt!(self;
            self.html_element("verbatim"),
            self.html_element("pre"),
        )?;
        Ok(vec![Block::CodeBlock(attr, content)])
    }

    fn literal(&mut self) -> Res<Vec<Block>> {
        let (attr, content) = self.html_element("literal")?;
        let format = attr
            .key_values
            .iter()
            .find(|(key, _)| key == "format")
            .map_or_else(|| "html".to_owned(), |(_, value)| value.clone());
        Ok(vec![Block::RawBlock(format, content)])
    }

    fn list(&mut self, prefix: &str) -> Res<Vec<Block>> {
        let key = (self.input_id, self.pos, prefix.to_owned(), self.allow_links);
        if let Some(memo) = self.list_memo.get(&key) {
            return match memo.clone() {
                Some((end, blocks)) => {
                    self.pos = end;
                    Ok(blocks)
                }
                None => Err(Fail::Backtrack),
            };
        }
        // Every alternative is wrapped in `attempt`, so failure never consumes.
        let result = alt!(self;
            self.attempt(|p| p.parse_list(prefix, false)),
            self.attempt(|p| p.parse_list(prefix, true)),
            self.definition_list(prefix),
        );
        match &result {
            Ok(blocks) => {
                self.list_memo.insert(key, Some((self.pos, blocks.clone())));
            }
            Err(Fail::Backtrack) => {
                self.list_memo.insert(key, None);
            }
            Err(Fail::TooDeep) => {}
        }
        result
    }

    fn parse_list(&mut self, prefix: &str, ordered: bool) -> Res<Vec<Block>> {
        let (indent, style) = self.look_ahead(|p| {
            p.string(prefix)?;
            let indent = p.many1(|p| p.string("   "))?.len();
            let style = if ordered {
                let style = p.satisfy(|ch| "1iIaA".contains(ch))?;
                p.string(". ")?;
                style
            } else {
                p.char_('*')?;
                p.char_(' ')?;
                '*'
            };
            Ok((indent, style))
        })?;
        let item_prefix = format!("{prefix}{}", "   ".repeat(indent));
        let marker = if ordered {
            Marker::Ordered(style)
        } else {
            Marker::Bullet
        };
        let items = self.many(|p| {
            p.string(&item_prefix)?;
            p.marker(marker)?;
            p.list_item_line(&item_prefix, marker)
        })?;
        let number_style = match style {
            '1' => ListNumberStyle::DefaultStyle,
            'i' => ListNumberStyle::LowerRoman,
            'I' => ListNumberStyle::UpperRoman,
            'a' => ListNumberStyle::LowerAlpha,
            'A' => ListNumberStyle::UpperAlpha,
            _ => return Ok(vec![Block::BulletList(items)]),
        };
        Ok(vec![Block::OrderedList(
            ListAttributes {
                start: 1,
                style: number_style,
                delimiter: ListNumberDelimiter::DefaultDelim,
            },
            items,
        )])
    }

    fn marker(&mut self, marker: Marker) -> Res<()> {
        match marker {
            Marker::Bullet => {
                self.char_('*')?;
                self.char_(' ')
            }
            Marker::Ordered(style) => {
                self.char_(style)?;
                self.string(". ")
            }
            Marker::Definition => self.string("$ "),
        }
    }

    fn definition_list(&mut self, prefix: &str) -> Res<Vec<Block>> {
        self.attempt(|p| {
            let indent = p.look_ahead(|p| {
                p.string(prefix)?;
                let indent = p.many1(|p| p.string("   "))?.len();
                p.string("$ ")?;
                Ok(indent)
            })?;
            let item_prefix = format!("{prefix}{}", "   ".repeat(indent));
            let items = p.many(|p| {
                p.string(&item_prefix)?;
                p.string("$ ")?;
                p.skip_spaces();
                let term = p.inlines1_till(Self::inline, |p| p.string(": "))?;
                let definition = p.list_item_line(&item_prefix, Marker::Definition)?;
                Ok((term, vec![definition]))
            })?;
            Ok(vec![Block::DefinitionList(items)])
        })
    }

    /// `listItemLine`: gather the item's line and its continuation lines
    /// (lines indented by at least three spaces that do not start a sibling
    /// item), then parse them as inlines and nested lists.
    fn list_item_line(&mut self, prefix: &str, marker: Marker) -> Res<Vec<Block>> {
        let mut text = String::new();
        let first = self.any_line()?;
        text.push_str(first.trim_end_matches(' '));
        text.push('\n');
        loop {
            let start = self.pos;
            let continuation = (|| {
                self.not_followed_by(|p| {
                    p.string(prefix)?;
                    p.marker(marker)
                })?;
                self.look_ahead(|p| p.string("   "))?;
                self.any_line()
            })();
            match continuation {
                Ok(line) => {
                    text.push_str(line.trim_end_matches(' '));
                    text.push('\n');
                }
                Err(Fail::Backtrack) if self.pos == start => break,
                Err(error) => return Err(error),
            }
        }
        let parts = self.parse_from_string(&text, |p| {
            p.many1(|p| alt!(p; p.list(prefix), p.list_item_inlines(prefix)))
        })?;
        Ok(parts.into_iter().flatten().collect())
    }

    fn list_item_inlines(&mut self, prefix: &str) -> Res<Vec<Block>> {
        let content = self.inlines1_till(Self::inline, |p| {
            alt!(p;
                p.attempt(|p| {
                    p.newline()?;
                    p.eof()
                }),
                p.attempt(|p| {
                    p.newline()?;
                    p.look_ahead(|p| p.list(prefix)).map(|_| ())
                }),
            )
        })?;
        Ok(plain(content))
    }

    fn table(&mut self) -> Res<Vec<Block>> {
        self.attempt(|p| {
            let head = p.option(None, |p| {
                p.many1_till(Self::table_header_cell, Self::newline)
                    .map(Some)
            })?;
            let rows = p.table_rows()?;
            Ok(vec![build_table(head, rows)])
        })
    }

    /// One or more rows. Text after them that opens a row and does not finish
    /// it undoes the table, and would undo one that starts at any of its rows.
    fn table_rows(&mut self) -> Res<Vec<Vec<Vec<Block>>>> {
        let mut starts = Vec::new();
        let rows = self.many1(|p| {
            let start = (p.input_id, p.pos, p.allow_links);
            let row = p.table_row()?;
            starts.push(start);
            Ok(row)
        });
        if matches!(rows, Err(Fail::Backtrack)) {
            self.unfinished_rows.extend(starts);
        }
        rows
    }

    /// Cells up to a line end. Cells go on over line ends, so what is no row
    /// from one bar on is remembered not to be one from the bars after it.
    fn table_row(&mut self) -> Res<Vec<Vec<Block>>> {
        let mut starts = Vec::new();
        let mut cells = Vec::new();
        let result = loop {
            let at_end = if starts.is_empty() {
                self.not_followed_by(Self::newline).map(|()| false)
            } else {
                self.at_end_of_many(Self::newline)
            };
            match at_end {
                Ok(true) => return Ok(cells),
                Ok(false) => {}
                Err(fail) => break fail,
            }
            let start = (self.input_id, self.pos, self.allow_links);
            if self.unfinished_rows.contains(&start) {
                // As after reading the cells.
                self.pos += 1;
                break Fail::Backtrack;
            }
            starts.push(start);
            match self.table_body_cell() {
                Ok(cell) => cells.push(cell),
                Err(fail) => break fail,
            }
        };
        if matches!(result, Fail::Backtrack) {
            // Without a cell the rows before it can still be a table.
            starts.retain(|(_, start, _)| *start < self.pos);
            self.unfinished_rows.extend(starts);
        }
        Err(result)
    }

    fn table_header_cell(&mut self) -> Res<(Alignment, Vec<Block>)> {
        self.attempt(|p| {
            p.char_('|')?;
            let left = p.skip_spaces();
            p.char_('*')?;
            let content = p.table_cell_content(|p| {
                p.char_('*')?;
                p.skip_spaces();
                p.char_('|')
            })?;
            p.char_('*')?;
            let right = p.skip_spaces();
            p.table_end_of_row()?;
            let alignment = if left >= 2 && left == right {
                Alignment::Center
            } else if left > right {
                Alignment::Right
            } else {
                Alignment::Left
            };
            Ok((alignment, content))
        })
    }

    fn table_body_cell(&mut self) -> Res<Vec<Block>> {
        self.char_('|')?;
        self.skip_spaces();
        let content = self.table_cell_content(|p| {
            p.skip_spaces();
            p.char_('|')
        })?;
        self.skip_spaces();
        self.table_end_of_row()?;
        Ok(content)
    }

    /// `optional tableEndOfRow`: consume a `|` that ends the line.
    fn table_end_of_row(&mut self) -> Res<()> {
        if self.peek() == Some('|') && self.input.get(self.pos + 1) == Some(&'\n') {
            self.pos += 1;
        }
        Ok(())
    }

    fn table_cell_content(&mut self, end: impl Fn(&mut Self) -> Res<()>) -> Res<Vec<Block>> {
        let content = self.inlines_till(
            |p| {
                alt!(p;
                    p.attempt(|p| {
                        p.char_('\\')?;
                        p.newline()?;
                        Ok(Vec::new())
                    }),
                    p.inline(),
                )
            },
            |p| p.look_ahead(|p| p.attempt(&end)),
        )?;
        Ok(plain(content))
    }

    fn block_quote(&mut self) -> Res<Vec<Block>> {
        let (_, parts) = self.html_content("blockquote", Self::block)?;
        Ok(vec![Block::BlockQuote(
            parts.into_iter().flatten().collect(),
        )])
    }

    fn noautolink(&mut self) -> Res<Vec<Block>> {
        let (_, content) = self.html_element("noautolink")?;
        let identifiers = self.identifiers.len();
        self.allow_links = false;
        let parts = self.attempt(|p| p.parse_from_string(&content, |p| p.many(Self::block)))?;
        // The reference restores the whole parser state captured before the
        // content, discarding headings registered inside it.
        self.identifiers.truncate(identifiers);
        self.allow_links = true;
        Ok(parts.into_iter().flatten().collect())
    }

    fn para(&mut self) -> Res<Vec<Block>> {
        let content = self.inlines1_till(Self::inline, |p| {
            p.look_ahead(|p| {
                alt!(p;
                    p.end_of_content(),
                    p.attempt(|p| {
                        p.blankline()?;
                        p.many1(Self::blankline).map(|_| ())
                    }),
                    p.attempt(|p| {
                        p.blankline()?;
                        p.block_elements().map(|_| ())
                    }),
                )
            })
        })?;
        if content.iter().all(|inline| matches!(inline, Inline::Space)) {
            return Ok(Vec::new());
        }
        Ok(vec![Block::Para(trim(content))])
    }

    // ---- HTML-like elements ------------------------------------------

    /// `htmlElement`: an opening tag, raw content up to the matching closing
    /// tag (or the end of input), trimmed of surrounding newlines.
    fn html_element(&mut self, tag: &str) -> Res<(Attr, String)> {
        self.attempt(|p| {
            let (end, attributes) = open_tag(&p.input, p.pos, tag).ok_or(Fail::Backtrack)?;
            p.pos = end;
            let mut content = String::new();
            loop {
                if let Some(end) = close_tag(&p.input, p.pos, tag) {
                    p.pos = end;
                    break;
                }
                if p.look_ahead(Self::end_of_content).is_ok() {
                    break;
                }
                content.push(p.any_char()?);
            }
            Ok((html_attr(attributes), content.trim_matches('\n').to_owned()))
        })
    }

    /// `parseHtmlContentWithAttrs`: parse an element's content with `parser`.
    fn html_content<T>(
        &mut self,
        tag: &str,
        parser: impl FnMut(&mut Self) -> Res<T>,
    ) -> Res<(Attr, Vec<T>)> {
        let (attr, content) = self.html_element(tag)?;
        let parsed = self.attempt(|p| {
            p.parse_from_string(&content, |p| p.many_till(parser, Self::end_of_content))
        })?;
        Ok((attr, parsed))
    }

    // ---- inlines -----------------------------------------------------

    fn inline(&mut self) -> Res<Inlines> {
        // Remembering words and spaces takes more than reading them again.
        if self
            .peek()
            .is_some_and(|ch| ch.is_alphanumeric() || ch.is_whitespace())
        {
            return self.inline_uncached();
        }
        let key = (self.input_id, self.pos, self.allow_links, self.quote);
        if let Some((end, memo)) = self.inline_memo.get(&key) {
            self.pos = *end;
            return memo.clone().ok_or(Fail::Backtrack);
        }
        let result = self.inline_uncached();
        match &result {
            Ok(inlines) => {
                self.inline_memo
                    .insert(key, (self.pos, Some(inlines.clone())));
            }
            Err(Fail::Backtrack) => {
                self.inline_memo.insert(key, (self.pos, None));
            }
            Err(Fail::TooDeep) => {}
        }
        result
    }

    fn inline_uncached(&mut self) -> Res<Inlines> {
        self.enter()?;
        let result = alt!(self;
            self.whitespace(),
            self.br(),
            self.macro_(),
            self.strong(),
            self.strong_html(),
            self.strong_and_emph(),
            self.emph(),
            self.emph_html(),
            self.bold_code(),
            self.link(),
            self.html_comment(),
            self.code(),
            self.code_html(),
            self.nop(),
            self.wiki_link(),
            self.auto_link(),
            self.str_(),
            self.smart_punctuation(),
            self.symbol(),
        );
        self.depth -= 1;
        result
    }

    fn whitespace(&mut self) -> Res<Inlines> {
        alt!(self;
            self.attempt(|p| {
                p.skip_spaces();
                p.linebreak()?;
                Ok(vec![Inline::Space])
            }),
            self.attempt(|p| {
                if p.skip_spaces() == 0 {
                    return Err(Fail::Backtrack);
                }
                Ok(vec![Inline::Space])
            }),
        )
    }

    /// A single newline that does not start a blank line.
    fn linebreak(&mut self) -> Res<()> {
        self.newline()?;
        self.not_followed_by(Self::newline)
    }

    fn br(&mut self) -> Res<Inlines> {
        self.attempt(|p| p.string("%BR%"))?;
        Ok(vec![Inline::LineBreak])
    }

    fn macro_(&mut self) -> Res<Inlines> {
        alt!(self;
            self.attempt(|p| {
                p.char_('%')?;
                let name = p.macro_name()?;
                let (content, key_values) = p.macro_attributes()?;
                p.char_('%')?;
                Ok(macro_span(name, key_values, vec![Inline::Str(content)]))
            }),
            self.enclosed("%", &|p, _| p.macro_name())
                .map(|names| macro_span(names.concat(), Vec::new(), Vec::new())),
        )
    }

    fn macro_name(&mut self) -> Res<String> {
        let first = self.satisfy(char::is_alphabetic)?;
        let mut name = String::from(first);
        while let Ok(ch) = self.satisfy(|ch| ch.is_alphanumeric() || ch == '_') {
            name.push(ch);
        }
        Ok(name)
    }

    /// `{ value key="value" ... }`: unnamed values joined by spaces, plus
    /// ordered key/value pairs.
    fn macro_attributes(&mut self) -> Res<(String, Vec<(String, String)>)> {
        self.char_('{')?;
        let marks = self.marks.entry(self.input_id).or_default();
        if marks.next(&self.input, "}", self.pos).is_none() {
            return Err(Fail::Backtrack);
        }
        self.skip_unicode_spaces();
        let attributes = self.many(|p| {
            let attribute = alt!(p;
                p.attempt(|p| {
                    let key = p.macro_name()?;
                    p.char_('=')?;
                    Ok(MacroAttribute::Pair(key, p.macro_value(false)?))
                }),
                p.attempt(|p| Ok(MacroAttribute::Content(p.macro_value(true)?))),
            )?;
            p.skip_unicode_spaces();
            Ok(attribute)
        })?;
        self.char_('}')?;
        let mut contents = Vec::new();
        let mut key_values = Vec::new();
        for attribute in attributes {
            match attribute {
                MacroAttribute::Content(content) => contents.push(content),
                MacroAttribute::Pair(key, value) => key_values.push((key, value)),
            }
        }
        Ok((contents.join(" "), key_values))
    }

    fn macro_value(&mut self, allow_spaces: bool) -> Res<String> {
        let value = alt!(self;
            self.attempt(|p| {
                p.char_('"')?;
                p.not_followed_by(Self::whitespace)?;
                let chars = p.many1_till(|p| p.satisfy(|ch| ch != '"'), |p| p.char_('"'))?;
                Ok(chars.into_iter().collect::<String>())
            }),
            self.many1(|p| p.satisfy(|ch| ch != '}' && (allow_spaces || ch != ' ')))
                .map(|chars| chars.into_iter().collect::<String>()),
        )?;
        Ok(from_entities(&value))
    }

    /// TWiki `enclosed`: `sep`, no leading white space, content up to a
    /// closing `sep` that is followed by white space, punctuation or the end.
    fn enclosed<T>(
        &mut self,
        mark: &str,
        content: &dyn Fn(&mut Self, Delimiter<'_>) -> Res<T>,
    ) -> Res<Vec<T>> {
        let sep = |p: &mut Self| p.string(mark);
        let opens = self.input[self.pos..]
            .iter()
            .copied()
            .take(mark.len())
            .eq(mark.chars());
        let closes = |next: Option<char>| next.is_none_or(ends_markup);
        if !opens
            || !self
                .closings
                .entry(self.input_id)
                .or_default()
                .occurs_where(&self.input, mark, self.pos + mark.len() + 1, closes)
        {
            return Err(Fail::Backtrack);
        }
        let end = |p: &mut Self| {
            p.attempt(|p| {
                sep(p)?;
                p.end_marker()
            })
        };
        self.attempt(|p| {
            sep(p)?;
            p.not_followed_by(Self::whitespace)?;
            p.many1_till(|p| content(p, &end), &end)
        })
    }

    fn end_marker(&mut self) -> Res<()> {
        match self.peek() {
            None => Ok(()),
            Some(ch) if ends_markup(ch) => Ok(()),
            Some(_) => Err(Fail::Backtrack),
        }
    }

    fn nested_inlines(&mut self, end: Delimiter<'_>) -> Res<Inlines> {
        alt!(self;
            self.attempt(|p| {
                let space = p.whitespace()?;
                p.not_followed_by(end)?;
                Ok(space)
            }),
            self.not_followed_by(Self::whitespace).and_then(|()| self.inline()),
        )
    }

    fn nested_string(&mut self, end: Delimiter<'_>) -> Res<String> {
        alt!(self;
            self.attempt(|p| {
                let start = p.pos;
                if p.skip_spaces() == 0 {
                    return Err(Fail::Backtrack);
                }
                let spaces: String = p.input[start..p.pos].iter().collect();
                p.not_followed_by(end)?;
                Ok(spaces)
            }),
            self.satisfy(Self::is_nonspace_char).map(String::from),
        )
    }

    fn strong(&mut self) -> Res<Inlines> {
        let parts = self.enclosed("*", &|p, end| p.nested_inlines(end))?;
        Ok(vec![Inline::Strong(concat(parts))])
    }

    fn strong_and_emph(&mut self) -> Res<Inlines> {
        let parts = self.enclosed("__", &|p, end| p.nested_inlines(end))?;
        Ok(vec![Inline::Emph(vec![Inline::Strong(concat(parts))])])
    }

    fn emph(&mut self) -> Res<Inlines> {
        let parts = self.enclosed("_", &|p, end| {
            p.not_followed_by(|p| p.char_('|'))?;
            p.nested_inlines(end)
        })?;
        Ok(vec![Inline::Emph(concat(parts))])
    }

    fn bold_code(&mut self) -> Res<Inlines> {
        let parts = self.enclosed("==", &|p, end| p.nested_string(end))?;
        Ok(vec![Inline::Strong(vec![Inline::Code(
            Attr::empty(),
            from_entities(&parts.concat()),
        )])])
    }

    fn code(&mut self) -> Res<Inlines> {
        let parts = self.enclosed("=", &|p, end| p.nested_string(end))?;
        Ok(vec![Inline::Code(
            Attr::empty(),
            from_entities(&parts.concat()),
        )])
    }

    fn strong_html(&mut self) -> Res<Inlines> {
        let (_, parts) = alt!(self;
            self.html_content("strong", Self::inline),
            self.html_content("b", Self::inline),
        )?;
        Ok(vec![Inline::Strong(concat(parts))])
    }

    fn emph_html(&mut self) -> Res<Inlines> {
        let (_, parts) = alt!(self;
            self.html_content("em", Self::inline),
            self.html_content("i", Self::inline),
        )?;
        Ok(vec![Inline::Emph(concat(parts))])
    }

    fn code_html(&mut self) -> Res<Inlines> {
        let (attr, chars) = self.html_content("code", Self::any_char)?;
        let text: String = chars.into_iter().collect();
        Ok(vec![Inline::Code(attr, from_entities(&text))])
    }

    fn html_comment(&mut self) -> Res<Inlines> {
        let rest = self.input.get(self.pos..).unwrap_or_default();
        if !rest.starts_with(&['<', '!', '-', '-']) {
            return Err(Fail::Backtrack);
        }
        let close = self
            .marks
            .entry(self.input_id)
            .or_default()
            .next(&self.input, "-->", self.pos + 4)
            .ok_or(Fail::Backtrack)?;
        self.pos = close + 3;
        Ok(Vec::new())
    }

    /// `[[target]]` or `[[target][label]]`. The target is kept verbatim;
    /// the label is parsed as inlines with links disabled.
    fn link(&mut self) -> Res<Inlines> {
        self.attempt(|p| {
            if !p.allow_links {
                return Err(Fail::Backtrack);
            }
            let identifiers = p.identifiers.len();
            p.allow_links = false;
            p.string("[[")?;
            // The target ends at the first bracket whatever follows.
            let marks = p.marks.entry(p.input_id).or_default();
            let end = marks.next(&p.input, "]", p.pos).ok_or(Fail::Backtrack)?;
            if !matches!(p.input.get(end + 1), Some('[' | ']')) {
                return Err(Fail::Backtrack);
            }
            let url = p.bracketed_text()?;
            let label = p.option(vec![Inline::Str(url.clone())], |p| {
                p.char_('[')?;
                let text = p.bracketed_text()?;
                let pieces = p.parse_from_string(&text, |p| p.many1(Self::inline))?;
                Ok(concat(pieces))
            })?;
            p.char_(']')?;
            p.identifiers.truncate(identifiers);
            p.allow_links = true;
            Ok(vec![Inline::Link(
                Attr::empty(),
                label,
                Target {
                    url,
                    title: String::new(),
                },
            )])
        })
    }

    /// One or more characters other than `]`, then the closing `]`.
    fn bracketed_text(&mut self) -> Res<String> {
        let text = self.many1(|p| p.satisfy(|ch| ch != ']'))?;
        self.char_(']')?;
        Ok(text.into_iter().collect())
    }

    /// `!Word` or `<nop>Word`: the following non-space run stays literal.
    fn nop(&mut self) -> Res<Inlines> {
        self.attempt(|p| {
            alt!(p;
                p.char_('!'),
                p.string_any_case("<nop>"),
            )?;
            let text: String = p
                .many1(|p| p.satisfy(Self::is_nonspace_char))?
                .into_iter()
                .collect();
            Ok(vec![Inline::Str(from_entities(&text))])
        })
    }

    /// A WikiWord: upper-case letters, lower-case letters or digits, then
    /// upper-case letters, then any alphanumerics (the whole alphanumeric run).
    fn wiki_link(&mut self) -> Res<Inlines> {
        if !self.allow_links {
            return Err(Fail::Backtrack);
        }
        let rest = self.input.get(self.pos..).unwrap_or_default();
        let length = rest.iter().take_while(|ch| ch.is_alphanumeric()).count();
        let word = &rest[..length];
        if !is_wiki_word(word) {
            return Err(Fail::Backtrack);
        }
        let word: String = word.iter().collect();
        self.pos += length;
        Ok(vec![Inline::Link(
            Attr {
                identifier: String::new(),
                classes: vec!["wikilink".to_owned()],
                key_values: Vec::new(),
            },
            vec![Inline::Str(word.clone())],
            Target {
                url: word,
                title: String::new(),
            },
        )])
    }

    fn auto_link(&mut self) -> Res<Inlines> {
        if !self.allow_links {
            return Err(Fail::Backtrack);
        }
        self.not_followed_by(Self::nop)?;
        let link = autolink::scan(&self.input, self.pos, self.input_id, &mut self.address_free)
            .ok_or(Fail::Backtrack)?;
        if !link
            .url
            .chars()
            .next_back()
            .is_some_and(|ch| ch == '/' || ch.is_alphanumeric())
        {
            return Err(Fail::Backtrack);
        }
        self.pos = link.end;
        Ok(vec![Inline::Link(
            Attr::empty(),
            vec![Inline::Str(link.text)],
            Target {
                url: link.url,
                title: String::new(),
            },
        )])
    }

    fn str_(&mut self) -> Res<Inlines> {
        let start = self.pos;
        while self.peek().is_some_and(char::is_alphanumeric) {
            self.pos += 1;
        }
        if self.pos > start {
            let text: String = self.input[start..self.pos].iter().collect();
            return Ok(vec![Inline::Str(text)]);
        }
        let (end, text) = character_reference(&self.input, self.pos).ok_or(Fail::Backtrack)?;
        self.pos = end;
        Ok(vec![Inline::Str(text)])
    }

    /// The `smart` extension: quotes, apostrophes, dashes and ellipses.
    fn smart_punctuation(&mut self) -> Res<Inlines> {
        if !self.smart {
            return Err(Fail::Backtrack);
        }
        let (text, length) = match self.peek().ok_or(Fail::Backtrack)? {
            '"' => {
                return self.quoted(
                    QuoteContext::Double,
                    QuoteType::DoubleQuote,
                    "\u{201c}",
                    "\u{201d}",
                );
            }
            '\'' | '\u{2019}' => {
                return self.quoted(
                    QuoteContext::Single,
                    QuoteType::SingleQuote,
                    "\u{2019}",
                    "\u{2019}",
                );
            }
            '-' if self.input[self.pos..].starts_with(&['-'; 3]) => ("\u{2014}", 3),
            '-' if self.input[self.pos..].starts_with(&['-'; 2]) => ("\u{2013}", 2),
            '.' if self.input[self.pos..].starts_with(&['.'; 3]) => ("\u{2026}", 3),
            _ => return Err(Fail::Backtrack),
        };
        self.pos += length;
        Ok(vec![Inline::Str(text.to_owned())])
    }

    /// A quotation, or the mark alone: `unclosed` where one could have started
    /// and `closing` elsewhere.
    fn quoted(
        &mut self,
        context: QuoteContext,
        kind: QuoteType,
        unclosed: &str,
        closing: &str,
    ) -> Res<Inlines> {
        let start = self.pos;
        let mark = self.input[start];
        self.pos += 1;
        let opens = self.quote != context
            && mark != '\u{2019}'
            && self.peek().is_some_and(Self::is_nonspace_char);
        if !opens {
            return Ok(vec![Inline::Str(closing.to_owned())]);
        }
        let outer = std::mem::replace(&mut self.quote, context);
        let identifiers = self.identifiers.len();
        let mut content = Vec::new();
        let closed = loop {
            let ends_word = kind == QuoteType::DoubleQuote
                || !self
                    .input
                    .get(self.pos + 1)
                    .is_some_and(|next| next.is_alphanumeric());
            if self.peek() == Some(mark) && ends_word {
                break kind == QuoteType::DoubleQuote || !content.is_empty();
            }
            match self.inline() {
                Ok(inlines) => content.push(inlines),
                Err(Fail::Backtrack) => break false,
                Err(failure) => {
                    self.quote = outer;
                    return Err(failure);
                }
            }
        };
        self.quote = outer;
        if closed {
            self.pos += 1;
            return Ok(vec![Inline::Quoted(kind, concat(content))]);
        }
        self.identifiers.truncate(identifiers);
        self.pos = start + 1;
        Ok(vec![Inline::Str(unclosed.to_owned())])
    }

    fn symbol(&mut self) -> Res<Inlines> {
        let ch = self.satisfy(Self::is_nonspace_char)?;
        Ok(vec![Inline::Str(ch.to_string())])
    }
}

fn plain(inlines: Vec<Inline>) -> Vec<Block> {
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

fn is_wiki_word(word: &[char]) -> bool {
    let uppers = word.iter().take_while(|ch| ch.is_uppercase()).count();
    let lowers = word[uppers..]
        .iter()
        .take_while(|ch| ch.is_lowercase() || ch.is_ascii_digit())
        .count();
    let second = word[uppers + lowers..]
        .iter()
        .take_while(|ch| ch.is_uppercase())
        .count();
    uppers > 0 && lowers > 0 && second > 0
}

fn macro_span(name: String, key_values: Vec<(String, String)>, content: Inlines) -> Inlines {
    let mut classes = vec!["twiki-macro".to_owned(), name];
    if let Some((_, class)) = key_values.iter().find(|(key, _)| key == "class") {
        classes.extend(class.split_whitespace().map(str::to_owned));
    }
    let key_values = key_values
        .into_iter()
        .filter(|(key, _)| key != "class")
        .collect();
    vec![Inline::Span(
        Attr {
            identifier: String::new(),
            classes,
            key_values,
        },
        content,
    )]
}

fn build_table(head: Option<Vec<(Alignment, Vec<Block>)>>, rows: Vec<Vec<Vec<Block>>>) -> Block {
    let (alignments, head_cells) = match head {
        Some(cells) => cells.into_iter().unzip(),
        None => {
            let width = rows.first().map_or(0, Vec::len);
            (vec![Alignment::Default; width], vec![Vec::new(); width])
        }
    };
    let width = alignments.len();
    let row = |cells: Vec<Vec<Block>>| {
        let mut cells: Vec<Cell> = cells
            .into_iter()
            .take(width)
            .map(|blocks| Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks,
            })
            .collect();
        let filled = crate::table_fill::row_width(cells.len(), width);
        cells.resize_with(filled, || Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: Vec::new(),
        });
        Row {
            attr: Attr::empty(),
            cells,
        }
    };
    let head_rows = if head_cells.is_empty() {
        Vec::new()
    } else {
        vec![row(head_cells)]
    };
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: alignments
            .into_iter()
            .map(|alignment| ColumnSpec {
                alignment,
                width: None,
            })
            .collect(),
        head: TableHead {
            attr: Attr::empty(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: rows.into_iter().map(row).collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}

// ---- tag scanning (tagsoup-compatible subset) -------------------------

fn is_tag_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(char::is_alphabetic)
        && chars.all(|ch| ch.is_alphanumeric() || matches!(ch, ':' | '-' | '_'))
}

/// The name at `start`, or the beginning of one that is longer than `longest`.
fn tag_name(input: &[char], start: usize, longest: usize) -> (usize, String) {
    let mut end = start;
    while end - start <= longest
        && input
            .get(end)
            .is_some_and(|ch| !ch.is_whitespace() && *ch != '/' && *ch != '>')
    {
        end += 1;
    }
    (end, input[start..end].iter().collect())
}

/// An opening tag named `tag` (case-insensitive) at `at`; returns the end
/// position and the lower-cased attributes in source order.
fn open_tag(input: &[char], at: usize, tag: &str) -> Option<(usize, Vec<(String, String)>)> {
    if input.get(at) != Some(&'<') {
        return None;
    }
    let (mut pos, name) = tag_name(input, at + 1, tag.len());
    if !is_tag_name(&name) || !name.eq_ignore_ascii_case(tag) {
        return None;
    }
    let mut attributes = Vec::new();
    loop {
        while input
            .get(pos)
            .is_some_and(|ch| ch.is_whitespace() || *ch == '/')
        {
            pos += 1;
        }
        match input.get(pos)? {
            '>' => return Some((pos + 1, attributes)),
            _ => {
                let start = pos;
                while input
                    .get(pos)
                    .is_some_and(|ch| !ch.is_whitespace() && !matches!(ch, '=' | '>' | '/'))
                {
                    pos += 1;
                }
                let key: String = input[start..pos].iter().collect();
                if !is_tag_name(&key) {
                    return None;
                }
                let mut value_pos = pos;
                while input.get(value_pos).is_some_and(|ch| ch.is_whitespace()) {
                    value_pos += 1;
                }
                let mut value = String::new();
                if input.get(value_pos) == Some(&'=') {
                    value_pos += 1;
                    while input.get(value_pos).is_some_and(|ch| ch.is_whitespace()) {
                        value_pos += 1;
                    }
                    match input.get(value_pos)? {
                        quote @ ('"' | '\'') => {
                            let close = input[value_pos + 1..].iter().position(|ch| ch == quote)?;
                            value = input[value_pos + 1..value_pos + 1 + close].iter().collect();
                            value_pos += close + 2;
                        }
                        _ => {
                            let start = value_pos;
                            while input
                                .get(value_pos)
                                .is_some_and(|ch| !ch.is_whitespace() && *ch != '>')
                            {
                                value_pos += 1;
                            }
                            value = input[start..value_pos].iter().collect();
                        }
                    }
                    pos = value_pos;
                }
                attributes.push((key.to_lowercase(), from_entities(&value)));
            }
        }
    }
}

/// A closing tag named `tag` (case-insensitive) at `at`; returns its end.
fn close_tag(input: &[char], at: usize, tag: &str) -> Option<usize> {
    if input.get(at) != Some(&'<') || input.get(at + 1) != Some(&'/') {
        return None;
    }
    let (pos, name) = tag_name(input, at + 2, tag.len());
    if !name.eq_ignore_ascii_case(tag) {
        return None;
    }
    let close = input[pos..].iter().position(|ch| *ch == '>')?;
    Some(pos + close + 1)
}

/// `htmlAttrToPandoc`: `id`, space-separated `class`, the rest in order.
fn html_attr(attributes: Vec<(String, String)>) -> Attr {
    let identifier = attributes
        .iter()
        .find(|(key, _)| key == "id")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let classes = attributes
        .iter()
        .find(|(key, _)| key == "class")
        .map(|(_, value)| value.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    let key_values = attributes
        .into_iter()
        .filter(|(key, _)| key != "id" && key != "class")
        .collect();
    Attr {
        identifier,
        classes,
        key_values,
    }
}
