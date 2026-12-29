//! txt2tags grammar, ported from Pandoc 3.14's `Txt2Tags` reader.
//!
//! The reference is a backtracking Parsec grammar whose output depends on
//! Parsec's commit rule: an alternative is tried only when the previous one
//! failed *without consuming input*, and only `try` ([`Parser::attempt`])
//! rewinds. A failing parser here leaves the position where it failed, and
//! "consumed" is judged by comparing positions. Nested content (list items,
//! block quotes and the bodies of inline marks) is re-parsed from extracted
//! text, as the reference does with `parseFromString`; such a chunk starts
//! at column 1, so a `%` there starts a comment when a newline ends its line.
use super::builder::{self, DefinitionItem, Inlines};
use super::uri;
use crate::common::closing::MarkPlaces;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MetaValue, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use std::collections::{BTreeMap, HashMap};

/// Maximum nesting of re-parsed chunks and inline marks. Pandoc has no
/// limit; this bound keeps pathological input from exhausting the stack.
pub(super) const MAX_NESTING: usize = 256;

/// Characters with a markup meaning (`specialChars` in the reference).
const SPECIAL: &str = "%*-_/|:+;";
const IMAGE_EXTENSIONS: &[&str] = &[".jpg", ".jpeg", ".gif", ".png", ".eps", ".bmp"];
const MACROS: &[&str] = &["date", "mtime", "infile", "outfile"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fail {
    /// An ordinary parse failure; consumption is judged by position.
    Backtrack,
    /// Nesting exceeded [`MAX_NESTING`]; never recovered by alternatives.
    TooDeep,
}

type Res<T> = Result<T, Fail>;
type Blocks = Vec<Block>;

/// Values substituted for `%%date`, `%%mtime`, `%%infile` and `%%outfile`.
pub(super) struct Macros {
    pub date: String,
    pub mtime: String,
    pub infile: String,
    pub outfile: String,
}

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

#[derive(Clone, Copy)]
enum Markup {
    Bold,
    Underline,
    Strike,
    Italic,
    Code,
    Raw,
    Tagged,
}

impl Markup {
    fn fence(self) -> char {
        match self {
            Markup::Bold => '*',
            Markup::Underline => '_',
            Markup::Strike => '-',
            Markup::Italic => '/',
            Markup::Code => '`',
            Markup::Raw => '"',
            Markup::Tagged => '\'',
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy)]
enum ListKind {
    Bullet,
    Ordered,
    Definition,
}

impl ListKind {
    fn marker(self) -> char {
        match self {
            ListKind::Bullet => '-',
            ListKind::Ordered => '+',
            ListKind::Definition => ':',
        }
    }
}

const NONE: u32 = u32::MAX;

/// Lazily built per-chunk look-up tables that turn the reference's repeated
/// forward scans (closing fences, `]`, image extensions) into O(1) queries.
#[derive(Default)]
struct ScanIndex {
    closers: [Option<Vec<u32>>; 7],
    bracket: Option<Vec<u32>>,
    image_extension: Option<Vec<u32>>,
    marks: MarkPlaces,
}

/// The input being parsed: the whole document or a re-parsed chunk.
struct Frame {
    input: Vec<char>,
    pos: usize,
    id: usize,
    index: ScanIndex,
}

type MemoKey = (usize, usize);
type Memo = HashMap<MemoKey, (usize, Res<Blocks>)>;

pub(super) struct Parser<'m> {
    input: Vec<char>,
    pos: usize,
    chunk_id: usize,
    index: ScanIndex,
    next_chunk_id: usize,
    meta: BTreeMap<String, MetaValue>,
    macros: &'m Macros,
    /// How many blanks a tab stands for where a list item goes on.
    tab_stop: usize,
    depth: usize,
    /// `list` and `quote` results by (chunk, position). Both are pure
    /// functions of that key, and the reference evaluates them once as the
    /// look-ahead of every line ending and again as the block itself, which
    /// is exponential in nesting depth without this memo.
    list_memo: Memo,
    quote_memo: Memo,
}

impl<'m> Parser<'m> {
    pub(super) fn new(text: &str, macros: &'m Macros, tab_stop: usize) -> Self {
        Self {
            input: text.chars().collect(),
            pos: 0,
            chunk_id: 0,
            index: ScanIndex::default(),
            next_chunk_id: 1,
            meta: BTreeMap::new(),
            macros,
            tab_stop,
            depth: 0,
            list_memo: HashMap::new(),
            quote_memo: HashMap::new(),
        }
    }

    /// The current position as a 1-based (line, column) pair.
    pub(super) fn line_and_column(&self) -> (usize, usize) {
        let before = &self.input[..self.pos.min(self.input.len())];
        let line = before.iter().filter(|ch| **ch == '\n').count() + 1;
        let column = before.iter().rev().take_while(|ch| **ch != '\n').count() + 1;
        (line, column)
    }

    pub(super) fn at_end(&self) -> bool {
        self.pos >= self.input.len()
    }

    /// `parseT2T`: the optional header (standalone only), then blocks.
    pub(super) fn document(
        &mut self,
        standalone: bool,
    ) -> Res<(BTreeMap<String, MetaValue>, Blocks)> {
        if standalone {
            self.header()?;
        }
        let blocks = self.parse_blocks()?;
        Ok((std::mem::take(&mut self.meta), blocks))
    }

    // ---- combinators -------------------------------------------------

    /// Parsec `try`.
    fn attempt<T>(&mut self, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let start = self.pos;
        let result = parser(self);
        if matches!(result, Err(Fail::Backtrack)) {
            self.pos = start;
        }
        result
    }

    fn look_ahead<T>(&mut self, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let start = self.pos;
        let value = parser(self)?;
        self.pos = start;
        Ok(value)
    }

    fn not_followed_by<T>(&mut self, parser: impl FnOnce(&mut Self) -> Res<T>) -> Res<()> {
        let start = self.pos;
        let result = parser(self);
        self.pos = start;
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
        loop {
            let start = self.pos;
            match end(self) {
                Ok(_) => return Ok(out),
                Err(Fail::Backtrack) if self.pos == start => {}
                Err(error) => return Err(error),
            }
            out.push(parser(self)?);
        }
    }

    /// `parseFromString'`: run `parser` over `chunk`, then resume the
    /// enclosing input where it was. The chunk need not be consumed fully.
    fn parse_from_string<T>(
        &mut self,
        chunk: Vec<char>,
        parser: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        if self.depth >= MAX_NESTING {
            return Err(Fail::TooDeep);
        }
        self.depth += 1;
        let id = self.next_chunk_id;
        self.next_chunk_id += 1;
        let saved = Frame {
            input: std::mem::replace(&mut self.input, chunk),
            pos: std::mem::replace(&mut self.pos, 0),
            id: std::mem::replace(&mut self.chunk_id, id),
            index: std::mem::take(&mut self.index),
        };
        let result = parser(self);
        self.input = saved.input;
        self.pos = saved.pos;
        self.chunk_id = saved.id;
        self.index = saved.index;
        self.depth -= 1;
        result
    }

    fn memoized(
        &mut self,
        select: fn(&mut Self) -> &mut Memo,
        parser: fn(&mut Self) -> Res<Blocks>,
    ) -> Res<Blocks> {
        let key = (self.chunk_id, self.pos);
        if let Some((end, result)) = select(self).get(&key) {
            let (end, result) = (*end, result.clone());
            self.pos = end;
            return result;
        }
        let result = parser(self);
        let end = self.pos;
        select(self).insert(key, (end, result.clone()));
        result
    }

    // ---- characters ----------------------------------------------------

    fn peek(&self) -> Option<char> {
        self.input.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.input.get(self.pos + offset).copied()
    }

    fn satisfy(&mut self, accept: impl Fn(char) -> bool) -> Res<char> {
        match self.peek() {
            Some(ch) if accept(ch) => {
                self.pos += 1;
                Ok(ch)
            }
            _ => Err(Fail::Backtrack),
        }
    }

    fn char(&mut self, expected: char) -> Res<char> {
        self.satisfy(|ch| ch == expected)
    }

    /// Parsec `string`: a partial match fails *after* consuming the
    /// matching prefix.
    fn string(&mut self, text: &str) -> Res<()> {
        for ch in text.chars() {
            self.char(ch)?;
        }
        Ok(())
    }

    fn newline(&mut self) -> Res<char> {
        self.char('\n')
    }

    fn eof(&mut self) -> Res<()> {
        if self.at_end() {
            Ok(())
        } else {
            Err(Fail::Backtrack)
        }
    }

    /// The reader's `space`: a literal blank, not a tab.
    fn space(&mut self) -> Res<char> {
        self.char(' ')
    }

    /// The reader's `spaces`: zero or more blanks.
    fn spaces(&mut self) -> usize {
        let start = self.pos;
        while self.peek() == Some(' ') {
            self.pos += 1;
        }
        self.pos - start
    }

    fn skip_space_chars(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    fn blankline(&mut self) -> Res<()> {
        self.attempt(|p| {
            p.skip_space_chars();
            p.newline().map(|_| ())
        })
    }

    fn blanklines(&mut self) -> Res<()> {
        self.many1(Self::blankline).map(|_| ())
    }

    /// `anyLine`: the rest of the line without its newline, which is
    /// consumed. Fails without consuming when no newline follows.
    fn any_line(&mut self) -> Res<String> {
        let start = self.pos;
        let end = self.input[start..]
            .iter()
            .position(|ch| *ch == '\n')
            .ok_or(Fail::Backtrack)?
            + start;
        self.pos = end + 1;
        Ok(self.input[start..end].iter().collect())
    }

    fn any_line_newline(&mut self) -> Res<String> {
        let mut line = self.any_line()?;
        line.push('\n');
        Ok(line)
    }

    fn at_line_start(&self) -> bool {
        if self.pos == 0 {
            true
        } else {
            self.input[self.pos - 1] == '\n'
        }
    }

    fn target(&self) -> String {
        match self.meta.get("target") {
            Some(MetaValue::String(target)) => target.clone(),
            Some(MetaValue::Inlines(inlines)) => match inlines.as_slice() {
                [Inline::Str(target)] => target.clone(),
                _ => "html".to_owned(),
            },
            _ => "html".to_owned(),
        }
    }

    // ---- header --------------------------------------------------------

    /// `parseHeader`: the three header lines (or one blank line), then
    /// `%!key: value` settings.
    fn header(&mut self) -> Res<()> {
        alt!(self; self.blankline(), self.header_lines())?;
        self.option((), Self::blanklines)?;
        let settings = self.many_till(Self::setting, |p| p.not_followed_by(Self::setting))?;
        // `foldr setMeta`: the first setting of a key wins.
        for (key, value) in settings.into_iter().rev() {
            self.meta.insert(key, MetaValue::String(value));
        }
        self.option((), Self::blanklines)
    }

    fn header_lines(&mut self) -> Res<()> {
        self.header_line("title", Self::line_inlines)?;
        self.header_line("author", |p| {
            let mut authors = vec![p.author()?];
            while p.char(';').is_ok() {
                authors.push(p.author()?);
            }
            p.newline()?;
            Ok(MetaValue::List(
                authors.into_iter().map(MetaValue::Inlines).collect(),
            ))
        })?;
        self.header_line("date", Self::line_inlines)
    }

    fn line_inlines(&mut self) -> Res<MetaValue> {
        let pieces = self.many_till(Self::inline, Self::newline)?;
        Ok(MetaValue::Inlines(builder::trim(builder::concat(pieces))))
    }

    fn author(&mut self) -> Res<Inlines> {
        let pieces = self.many(|p| {
            p.not_followed_by(|p| alt!(p; p.char(';'), p.newline()))?;
            p.inline()
        })?;
        Ok(builder::trim(builder::concat(pieces)))
    }

    fn header_line(
        &mut self,
        field: &str,
        parser: impl FnOnce(&mut Self) -> Res<MetaValue>,
    ) -> Res<()> {
        let start = self.pos;
        match self.blankline() {
            Ok(()) => Ok(()),
            Err(Fail::Backtrack) if self.pos == start => {
                let value = parser(self)?;
                self.meta.insert(field.to_owned(), value);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// `%!keyword: value`, both lower-cased; blanks around the keyword and
    /// before the value are dropped, and so are blanks after the line's end.
    fn setting(&mut self) -> Res<(String, String)> {
        self.string("%!")?;
        self.spaces();
        let start = self.pos;
        while self.peek().is_some_and(uri::is_alpha_num) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(Fail::Backtrack);
        }
        let keyword = self.lower(start, self.pos);
        self.spaces();
        self.char(':')?;
        self.spaces();
        let start = self.pos;
        while self.peek().is_some_and(|ch| ch != '\n') {
            self.pos += 1;
        }
        let value = self.lower(start, self.pos);
        self.newline()?;
        self.spaces();
        Ok((keyword, value))
    }

    /// `Data.Text.toLower` (full, context-free case mapping).
    fn lower(&self, start: usize, end: usize) -> String {
        self.input[start..end]
            .iter()
            .flat_map(|ch| ch.to_lowercase())
            .collect()
    }

    // ---- blocks --------------------------------------------------------

    /// `parseBlocks`: blocks until the end of the current input.
    fn parse_blocks(&mut self) -> Res<Blocks> {
        let blocks = self.many_till(Self::block, Self::eof)?;
        Ok(blocks.into_iter().flatten().collect())
    }

    fn block(&mut self) -> Res<Blocks> {
        alt!(self;
            self.blanklines().map(|()| Vec::new()),
            self.quote(),
            self.hrule(),
            self.title(),
            self.comment_block(),
            self.verbatim(),
            self.raw_block(),
            self.tagged_block(),
            self.list(),
            self.table(),
            self.para(),
        )
    }

    /// Tab-indented lines, re-parsed as the blocks of a `BlockQuote`.
    fn quote(&mut self) -> Res<Blocks> {
        self.memoized(|p| &mut p.quote_memo, Self::quote_uncached)
    }

    fn quote_uncached(&mut self) -> Res<Blocks> {
        self.attempt(|p| {
            p.look_ahead(|p| p.char('\t'))?;
            let lines = p.many1(|p| {
                p.char('\t')?;
                p.spaces();
                p.any_line()
            })?;
            let mut chunk = lines.join("\n");
            chunk.push_str("\n\n");
            let contents = p.parse_from_string(chunk.chars().collect(), Self::parse_blocks)?;
            Ok(vec![Block::BlockQuote(contents)])
        })
    }

    /// A line of at least 20 `=`, `-` or `_` characters.
    fn hrule(&mut self) -> Res<Blocks> {
        self.attempt(|p| {
            p.spaces();
            let start = p.pos;
            while matches!(p.peek(), Some('=' | '-' | '_')) {
                p.pos += 1;
            }
            if p.pos - start < 20 {
                return Err(Fail::Backtrack);
            }
            p.blankline()?;
            Ok(vec![Block::HorizontalRule])
        })
    }

    fn title(&mut self) -> Res<Blocks> {
        self.attempt(|p| alt!(p; p.balanced_title('+'), p.balanced_title('=')))
    }

    /// `= Title =` … `===== Title =====` (or with `+`), optionally followed
    /// by `[label]`, which becomes the identifier.
    fn balanced_title(&mut self, fence: char) -> Res<Blocks> {
        self.attempt(|p| {
            p.spaces();
            let start = p.pos;
            while p.peek() == Some(fence) {
                p.pos += 1;
            }
            let level = p.pos - start;
            if level == 0 || level > 5 {
                return Err(Fail::Backtrack);
            }
            // manyTillChar (noneOf "\n\r") (count level (char fence)); the
            // closing `count` is not wrapped in `try`.
            let text_start = p.pos;
            let text_end = loop {
                let here = p.pos;
                let mut matched = 0;
                while matched < level && p.peek() == Some(fence) {
                    p.pos += 1;
                    matched += 1;
                }
                if matched == level {
                    break here;
                }
                if matched > 0 {
                    return Err(Fail::Backtrack);
                }
                p.satisfy(|ch| ch != '\n' && ch != '\r')?;
            };
            let heading: String = p.input[text_start..text_end].iter().collect();
            let label = p.option(None, |p| p.label().map(Some))?;
            p.skip_space_chars();
            p.newline()?;
            let attr = Attr {
                identifier: label.unwrap_or_default(),
                ..Attr::empty()
            };
            Ok(vec![Block::Header(
                level as i64,
                attr,
                builder::trim(builder::text(&heading)),
            )])
        })
    }

    /// `enclosed (char '[') (char ']') (alphaNum <|> oneOf "_-")`.
    fn label(&mut self) -> Res<String> {
        self.attempt(|p| {
            p.char('[')?;
            let is_label = |ch: char| uri::is_alpha_num(ch) || ch == '_' || ch == '-';
            let start = p.pos;
            p.satisfy(is_label)?;
            while p.peek() != Some(']') {
                p.satisfy(is_label)?;
            }
            let label: String = p.input[start..p.pos].iter().collect();
            p.pos += 1;
            Ok(label)
        })
    }

    /// A `%%%` comment area, or a comment line.
    fn comment_block(&mut self) -> Res<Blocks> {
        alt!(self;
            self.attempt(|p| p.markup_area("%%%").map(|_| Vec::new())),
            self.comment().map(|()| Vec::new()),
        )
    }

    /// A line starting with `%` in column 1 (but not a macro).
    fn comment(&mut self) -> Res<()> {
        self.attempt(|p| {
            if !p.at_line_start() {
                return Err(Fail::Backtrack);
            }
            p.not_followed_by(Self::macro_inline)?;
            p.char('%')?;
            p.any_line()?;
            Ok(())
        })
    }

    fn verbatim(&mut self) -> Res<Blocks> {
        self.generic_block("```", |text| Block::CodeBlock(Attr::empty(), text))
    }

    fn raw_block(&mut self) -> Res<Blocks> {
        self.generic_block("\"\"\"", |text| Block::Para(vec![Inline::Str(text)]))
    }

    fn tagged_block(&mut self) -> Res<Blocks> {
        let target = self.target();
        self.generic_block("'''", move |text| Block::RawBlock(target, text))
    }

    /// `genericBlock anyLineNewline`: an area between fence lines, or a
    /// fence, a blank and the rest of one line.
    fn generic_block(&mut self, fence: &str, build: impl FnOnce(String) -> Block) -> Res<Blocks> {
        let start = self.pos;
        let text = match self.attempt(|p| p.markup_area(fence)) {
            Err(Fail::Backtrack) if self.pos == start => self.attempt(|p| {
                p.string(fence)?;
                p.space()?;
                p.any_line_newline()
            })?,
            other => other?,
        };
        Ok(vec![build(text)])
    }

    /// `blockMarkupArea anyLineNewline`: the fence alone on a line, then
    /// lines up to a closing fence line or the end of input.
    fn markup_area(&mut self, fence: &str) -> Res<String> {
        self.string(fence)?;
        self.blankline()?;
        let lines = self.many_till(Self::any_line_newline, |p| {
            alt!(p; p.eof(), {
                p.string(fence)?;
                p.blankline()
            })
        })?;
        Ok(lines.concat())
    }

    fn list(&mut self) -> Res<Blocks> {
        self.memoized(|p| &mut p.list_memo, Self::list_uncached)
    }

    fn list_uncached(&mut self) -> Res<Blocks> {
        alt!(self;
            self.items_list(ListKind::Bullet),
            self.items_list(ListKind::Ordered),
            self.definition_list(),
        )
    }

    fn items_list(&mut self, kind: ListKind) -> Res<Blocks> {
        let items = self.many1(|p| p.list_item(kind, Self::parse_blocks))?;
        let items = builder::compactify(items);
        Ok(vec![match kind {
            ListKind::Ordered => Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                items,
            ),
            _ => Block::BulletList(items),
        }])
    }

    fn definition_list(&mut self) -> Res<Blocks> {
        self.attempt(|p| {
            let items = p.many1(|p| p.list_item(ListKind::Definition, Self::definition_item))?;
            Ok(vec![Block::DefinitionList(builder::compactify_dl(items))])
        })
    }

    /// `definitionListEnd`: the term up to the first newline, then blocks.
    fn definition_item(&mut self) -> Res<DefinitionItem> {
        let term = self.many_till(Self::inline, Self::newline)?;
        let definition = self.parse_blocks()?;
        Ok((builder::concat(term), vec![definition]))
    }

    /// `genericListStart`: indentation, the marker and exactly one blank.
    /// Returns the continuation indent (indentation plus two).
    fn list_start(&mut self, kind: ListKind) -> Res<usize> {
        self.attempt(|p| {
            let start = p.pos;
            p.skip_space_chars();
            let indent = p.pos - start;
            p.char(kind.marker())?;
            p.space()?;
            p.not_followed_by(Self::space)?;
            Ok(indent + 2)
        })
    }

    /// One list item: its first line, an optional blank line and indented
    /// continuation lines, re-parsed by `end` with the indentation removed.
    fn list_item<T>(&mut self, kind: ListKind, end: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        self.attempt(|p| {
            let indent = p.list_start(kind)?;
            let mut chunk = p.any_line_newline()?;
            if p.option(false, |p| p.blankline().map(|()| true))? {
                chunk.push('\n');
            }
            for continuation in p.many(|p| p.list_continuation(indent))? {
                chunk.push_str(&continuation);
            }
            p.parse_from_string(chunk.chars().collect(), end)
        })
    }

    fn list_continuation(&mut self, indent: usize) -> Res<String> {
        self.attempt(|p| {
            p.not_followed_by(|p| {
                p.blankline()?;
                p.blankline()
            })?;
            let lines = p.many1(|p| {
                p.attempt(|p| {
                    p.indent_with(indent)?;
                    p.any_line_newline()
                })
            })?;
            let mut text = lines.concat();
            for _ in p.many(Self::blankline)? {
                text.push('\n');
            }
            Ok(text)
        })
    }

    /// `indentWith`: `count` blanks, where a tab may stand for as many as the
    /// tab stop once that many are left.
    fn indent_with(&mut self, mut count: usize) -> Res<()> {
        self.attempt(|p| {
            loop {
                let spaces = p.attempt(|p| {
                    for _ in 0..count {
                        p.space()?;
                    }
                    Ok(())
                });
                if spaces.is_ok() || count < p.tab_stop {
                    return spaces;
                }
                p.char('\t')?;
                count -= p.tab_stop;
            }
        })
    }

    fn table(&mut self) -> Res<Blocks> {
        self.attempt(|p| {
            let header = p.option(Vec::new(), |p| p.attempt(|p| p.table_row(true)))?;
            let rows = p.many1(|p| {
                p.many(Self::comment)?;
                p.table_row(false)
            })?;
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            let alignments: Vec<Alignment> = (0..columns)
                .map(|column| {
                    let mut cells = rows.iter().filter_map(|row| row.get(column));
                    let first = cells.next().map_or(Alignment::Default, |cell| cell.0);
                    if cells.all(|cell| cell.0 == first) {
                        first
                    } else {
                        Alignment::Default
                    }
                })
                .collect();
            let to_row = |cells: Vec<Blocks>| Row {
                attr: Attr::empty(),
                cells: cells
                    .into_iter()
                    .map(|blocks| Cell {
                        attr: Attr::empty(),
                        alignment: Alignment::Default,
                        row_span: 1,
                        column_span: 1,
                        blocks,
                    })
                    .collect(),
            };
            let pad = |cells: Vec<(Alignment, Blocks)>| {
                let mut cells: Vec<Blocks> = cells.into_iter().map(|cell| cell.1).collect();
                cells.resize_with(crate::table_fill::row_width(cells.len(), columns), Vec::new);
                cells
            };
            let head_rows = if header.is_empty() {
                Vec::new()
            } else {
                vec![to_row(pad(header))]
            };
            let body_rows = rows.into_iter().map(|row| to_row(pad(row))).collect();
            Ok(vec![Block::Table(Box::new(Table {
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
                    body_rows,
                }],
                foot: TableFoot {
                    attr: Attr::empty(),
                    rows: Vec::new(),
                },
            }))])
        })
    }

    /// `genericRow`: blanks, `|` (or `||` for the header row), then cells
    /// up to the end of the line.
    fn table_row(&mut self, header: bool) -> Res<Vec<(Alignment, Blocks)>> {
        self.attempt(|p| {
            p.spaces();
            p.string(if header { "||" } else { "|" })?;
            p.many_till(Self::table_cell, Self::newline)
        })
    }

    /// A cell: inlines between blank padding; the padding decides the
    /// alignment (more on the right: left-aligned, equal: centred).
    fn table_cell(&mut self) -> Res<(Alignment, Blocks)> {
        self.attempt(|p| {
            let left = p.look_ahead(|p| {
                let count = p.spaces();
                if count == 0 {
                    Err(Fail::Backtrack)
                } else {
                    Ok(count)
                }
            })?;
            let content = p.many_till(Self::inline, |p| {
                p.attempt(|p| p.look_ahead(Self::cell_end))
            })?;
            let right = p.spaces();
            let alignment = match left.cmp(&right) {
                std::cmp::Ordering::Less => Alignment::Left,
                std::cmp::Ordering::Equal => Alignment::Center,
                std::cmp::Ordering::Greater => Alignment::Right,
            };
            p.end_of_cell()?;
            Ok((
                alignment,
                builder::plain(builder::trim(builder::concat(content))),
            ))
        })
    }

    fn cell_end(&mut self) -> Res<()> {
        alt!(self; self.newline().map(|_| ()), {
            if self.spaces() == 0 {
                Err(Fail::Backtrack)
            } else {
                self.end_of_cell()
            }
        })
    }

    fn end_of_cell(&mut self) -> Res<()> {
        if self.peek() == Some('|') {
            while self.peek() == Some('|') {
                self.pos += 1;
            }
            return Ok(());
        }
        self.look_ahead(Self::newline).map(|_| ())
    }

    /// Inlines, then a `Para` if a newline follows that does not start a
    /// bullet or ordered list, else a `Plain`.
    fn para(&mut self) -> Res<Blocks> {
        self.attempt(|p| {
            let inlines = p.parse_inlines()?;
            let newline = p.option(false, |p| p.newline().map(|_| true))?;
            let is_para = newline
                && match p.not_followed_by(Self::list_marker) {
                    Ok(()) => true,
                    Err(Fail::Backtrack) => false,
                    Err(error) => return Err(error),
                };
            Ok(if is_para {
                vec![Block::Para(inlines)]
            } else {
                builder::plain(inlines)
            })
        })
    }

    fn list_marker(&mut self) -> Res<usize> {
        alt!(self;
            self.list_start(ListKind::Bullet),
            self.list_start(ListKind::Ordered),
        )
    }

    // ---- inlines -------------------------------------------------------

    fn parse_inlines(&mut self) -> Res<Inlines> {
        // Joined at once, since a list for each word takes several times the
        // memory of the words.
        let mut inlines = self.inline()?;
        loop {
            let start = self.pos;
            match self.inline() {
                Ok(more) => builder::append(&mut inlines, more),
                Err(Fail::Backtrack) if self.pos == start => break,
                Err(error) => return Err(error),
            }
            if self.pos == start {
                break;
            }
        }
        Ok(builder::trim(inlines))
    }

    fn inline(&mut self) -> Res<Inlines> {
        alt!(self;
            self.endline(),
            self.macro_inline(),
            self.comment().map(|()| Vec::new()),
            self.whitespace(),
            self.url(),
            self.link(),
            self.image(),
            self.inline_markup(Markup::Bold),
            self.inline_markup(Markup::Underline),
            self.inline_markup(Markup::Code),
            self.inline_markup(Markup::Raw),
            self.inline_markup(Markup::Tagged),
            self.inline_markup(Markup::Strike),
            self.inline_markup(Markup::Italic),
            self.str_inline(),
            self.symbol(),
        )
    }

    /// A newline that continues the paragraph: the next line must not be
    /// blank or start another block.
    fn endline(&mut self) -> Res<Inlines> {
        self.attempt(|p| {
            p.newline()?;
            p.not_followed_by(Self::blankline)?;
            p.not_followed_by(Self::hrule)?;
            p.not_followed_by(Self::title)?;
            p.not_followed_by(Self::verbatim)?;
            p.not_followed_by(Self::raw_block)?;
            p.not_followed_by(Self::tagged_block)?;
            p.not_followed_by(Self::quote)?;
            p.not_followed_by(Self::list)?;
            p.not_followed_by(Self::table)?;
            Ok(vec![Inline::SoftBreak])
        })
    }

    /// `%%date`, `%%mtime`, `%%infile`, `%%outfile` with an optional
    /// `(format)`. Names match case-insensitively, but only the lower-case
    /// spellings expand; others expand to nothing.
    fn macro_inline(&mut self) -> Res<Inlines> {
        self.attempt(|p| {
            p.string("%%")?;
            let name = p.macro_name()?;
            p.option((), |p| {
                p.attempt(|p| {
                    p.char('(')?;
                    if p.peek().is_some_and(char::is_whitespace) {
                        return Err(Fail::Backtrack);
                    }
                    p.satisfy(|_| true)?;
                    while p.char(')').is_err() {
                        p.satisfy(|_| true)?;
                    }
                    Ok(())
                })
            })?;
            p.look_ahead(|p| {
                p.satisfy(|ch| ch == ' ' || ch == '\t' || ch == '\n' || SPECIAL.contains(ch))
            })?;
            let value = match name.as_str() {
                "date" => &p.macros.date,
                "mtime" => &p.macros.mtime,
                "infile" => &p.macros.infile,
                "outfile" => &p.macros.outfile,
                _ => return Ok(Vec::new()),
            };
            Ok(vec![Inline::Str(value.clone())])
        })
    }

    /// `oneOfStringsCI`: the longest macro name matching case-insensitively,
    /// returned as spelled in the source.
    fn macro_name(&mut self) -> Res<String> {
        let matches = |name: &str| {
            name.chars().enumerate().all(|(offset, expected)| {
                self.peek_at(offset)
                    .is_some_and(|ch| simple_lower(ch) == expected)
            })
        };
        let length = MACROS
            .iter()
            .filter(|name| matches(name))
            .map(|name| name.len())
            .max()
            .ok_or(Fail::Backtrack)?;
        let name: String = self.input[self.pos..self.pos + length].iter().collect();
        self.pos += length;
        Ok(name)
    }

    fn whitespace(&mut self) -> Res<Inlines> {
        self.satisfy(|ch| ch == ' ' || ch == '\t')?;
        Ok(vec![Inline::Space])
    }

    /// A bare URL or e-mail address.
    fn url(&mut self) -> Res<Inlines> {
        // Only the `@` tells a mail address from a word, however long it is.
        let marks = &self.index.marks;
        let word_end = marks.next_of(&self.input, &[" ", "\t", "\n"], self.pos);
        let has_at_sign = marks
            .next(&self.input, "@", self.pos)
            .is_some_and(|at| word_end.is_none_or(|end| at < end));
        let found = uri::autolink(&self.input, self.pos, has_at_sign).ok_or(Fail::Backtrack)?;
        self.pos = found.end;
        Ok(vec![Inline::Link(
            Attr::empty(),
            vec![Inline::Str(found.text)],
            Target {
                url: found.target,
                title: String::new(),
            },
        )])
    }

    fn link(&mut self) -> Res<Inlines> {
        alt!(self; self.attempt(Self::image_link), self.title_link())
    }

    /// `[[image.png] target]`: an image linking to `target`.
    fn image_link(&mut self) -> Res<Inlines> {
        self.attempt(|p| {
            p.char('[')?;
            let body = p.image()?;
            if p.spaces() == 0 {
                return Err(Fail::Backtrack);
            }
            let start = p.pos;
            while p.peek() != Some(']') {
                p.satisfy(|ch| !matches!(ch, '\n' | '\r' | ' '))?;
            }
            let target: String = p.input[start..p.pos].iter().collect();
            p.pos += 1;
            Ok(vec![Inline::Link(
                Attr::empty(),
                body,
                Target {
                    url: target,
                    title: String::new(),
                },
            )])
        })
    }

    /// `[label words target]`: blank-separated words up to `]`; the last is
    /// the target (non-empty), the others the label.
    fn title_link(&mut self) -> Res<Inlines> {
        if self.peek() != Some('[') || self.peek_at(1) == Some(' ') {
            return Err(Fail::Backtrack);
        }
        let close = self.next_bracket(self.pos + 1).ok_or(Fail::Backtrack)?;
        let inner: String = self.input[self.pos + 1..close].iter().collect();
        let tokens: Vec<&str> = inner.split(' ').collect();
        let Some((target, label)) = tokens.split_last() else {
            return Err(Fail::Backtrack);
        };
        if label.is_empty() || target.is_empty() {
            return Err(Fail::Backtrack);
        }
        let label = builder::text(&label.join(" "));
        let target = (*target).to_owned();
        self.pos = close + 1;
        Ok(vec![Inline::Link(
            Attr::empty(),
            label,
            Target {
                url: target,
                title: String::new(),
            },
        )])
    }

    /// `[path.ext]` for the extensions txt2tags treats as images.
    fn image(&mut self) -> Res<Inlines> {
        if self.peek() != Some('[') {
            return Err(Fail::Backtrack);
        }
        let at = self
            .next_image_extension(self.pos + 1)
            .ok_or(Fail::Backtrack)?;
        let extension =
            uri::longest_prefix(&self.input, at, IMAGE_EXTENSIONS).ok_or(Fail::Backtrack)?;
        let end = at + extension.len();
        if self.input.get(end) != Some(&']') {
            return Err(Fail::Backtrack);
        }
        let path: String = self.input[self.pos + 1..end].iter().collect();
        self.pos = end + 1;
        Ok(vec![Inline::Image(
            Attr::empty(),
            Vec::new(),
            Target {
                url: path,
                title: String::new(),
            },
        )])
    }

    /// `inlineMarkup`: a run of two or more fence characters, content up to
    /// a doubled fence preceded by a non-blank, and the closing run. Extra
    /// fence characters beyond two stay literal inside the mark; a lone run
    /// of five or more marks its own middle.
    fn inline_markup(&mut self, markup: Markup) -> Res<Inlines> {
        self.attempt(|p| {
            let fence = markup.fence();
            let start = p.pos;
            while p.peek() == Some(fence) {
                p.pos += 1;
            }
            let opening = p.pos - start;
            if opening < 2 || (opening == 2 && p.peek() == Some(' ')) {
                return Err(Fail::Backtrack);
            }
            let Some(close) = p.closer(markup, p.pos) else {
                if opening < 5 {
                    return Err(Fail::Backtrack);
                }
                let middle = fence.to_string().repeat(opening - 4);
                return p.build_markup(markup, String::new(), Vec::new(), middle, true);
            };
            // `close` is the last content character; the closing run follows.
            let body: Vec<char> = p.input[p.pos..=close].to_vec();
            p.pos = close + 1;
            let closing_start = p.pos;
            while p.peek() == Some(fence) {
                p.pos += 1;
            }
            let closing = p.pos - closing_start;
            let extra = |count: usize| fence.to_string().repeat(count.saturating_sub(2));
            p.build_markup(markup, extra(opening), body, extra(closing), false)
        })
    }

    /// Assemble a mark from its literal opening extra, re-parsed body and
    /// literal closing extra (`lone` marks a bare run like `*****`).
    fn build_markup(
        &mut self,
        markup: Markup,
        opening: String,
        body: Vec<char>,
        closing: String,
        lone: bool,
    ) -> Res<Inlines> {
        let literal = |text: String| {
            if text.is_empty() {
                Vec::new()
            } else {
                vec![Inline::Str(text)]
            }
        };
        match markup {
            Markup::Bold | Markup::Underline | Markup::Strike | Markup::Italic => {
                let mut content = literal(opening);
                if !lone {
                    let pieces = self.parse_from_string(body, |p| p.many(Self::inline))?;
                    builder::append(&mut content, builder::concat(pieces));
                }
                builder::append(&mut content, literal(closing));
                Ok(vec![match markup {
                    Markup::Bold => Inline::Strong(content),
                    Markup::Underline => Inline::Underline(content),
                    Markup::Strike => Inline::Strikeout(content),
                    _ => Inline::Emph(content),
                }])
            }
            Markup::Code | Markup::Raw | Markup::Tagged => {
                let mut text = opening;
                text.extend(body);
                text.push_str(&closing);
                Ok(match markup {
                    Markup::Code => vec![Inline::Code(Attr::empty(), text)],
                    Markup::Raw => builder::text(&text),
                    _ => vec![Inline::RawInline(self.target(), text)],
                })
            }
        }
    }

    fn str_inline(&mut self) -> Res<Inlines> {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|ch| !SPECIAL.contains(ch) && !matches!(ch, '\n' | '\r' | ' '))
        {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(Fail::Backtrack);
        }
        Ok(vec![Inline::Str(
            self.input[start..self.pos].iter().collect(),
        )])
    }

    fn symbol(&mut self) -> Res<Inlines> {
        let ch = self.satisfy(|ch| SPECIAL.contains(ch) || ch == '[' || ch == ']')?;
        Ok(vec![Inline::Str(ch.to_string())])
    }

    // ---- scan indexes ----------------------------------------------------

    /// The last content character of a mark whose content starts at `from`:
    /// the first non-blank character followed by two fence characters,
    /// before the first line break (which itself may qualify).
    fn closer(&mut self, markup: Markup, from: usize) -> Option<usize> {
        let fence = markup.fence();
        let input = &self.input;
        let table = self.index.closers[markup.index()].get_or_insert_with(|| {
            let mut table = vec![NONE; input.len() + 1];
            for at in (0..input.len()).rev() {
                let is_closer = input[at] != ' '
                    && input.get(at + 1) == Some(&fence)
                    && input.get(at + 2) == Some(&fence);
                table[at] = if is_closer {
                    at as u32
                } else if matches!(input[at], '\n' | '\r') {
                    NONE
                } else {
                    table[at + 1]
                };
            }
            table
        });
        let found = table[from.min(input.len())];
        (found != NONE).then_some(found as usize)
    }

    /// The first `]` at or after `from`.
    fn next_bracket(&mut self, from: usize) -> Option<usize> {
        let input = &self.input;
        let table = self.index.bracket.get_or_insert_with(|| {
            let mut table = vec![NONE; input.len() + 1];
            for at in (0..input.len()).rev() {
                table[at] = if input[at] == ']' {
                    at as u32
                } else {
                    table[at + 1]
                };
            }
            table
        });
        let found = table[from.min(input.len())];
        (found != NONE).then_some(found as usize)
    }

    /// `manyUntil (noneOf "\n\t\r ") (oneOfStrings extensions)` from `from`:
    /// the first image extension before any white space.
    fn next_image_extension(&mut self, from: usize) -> Option<usize> {
        let input = &self.input;
        let table = self.index.image_extension.get_or_insert_with(|| {
            let mut table = vec![NONE; input.len() + 1];
            for at in (0..input.len()).rev() {
                table[at] = if uri::longest_prefix(input, at, IMAGE_EXTENSIONS).is_some() {
                    at as u32
                } else if matches!(input[at], '\n' | '\t' | '\r' | ' ') {
                    NONE
                } else {
                    table[at + 1]
                };
            }
            table
        });
        let found = table[from.min(input.len())];
        (found != NONE).then_some(found as usize)
    }
}

/// Haskell's simple `toLower` for one character.
fn simple_lower(ch: char) -> char {
    if ch == '\u{130}' {
        return 'i';
    }
    let mut lower = ch.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => ch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn macros() -> Macros {
        Macros {
            date: "2000-01-02".into(),
            mtime: String::new(),
            infile: "in.t2t".into(),
            outfile: String::new(),
        }
    }

    fn blocks(text: &str) -> Blocks {
        let macros = macros();
        let mut parser = Parser::new(text, &macros, 4);
        parser.document(false).unwrap().1
    }

    #[test]
    fn mark_body_comment_needs_a_newline_ending_its_line() {
        assert_eq!(
            blocks("**%x**\n\n"),
            [Block::Para(vec![Inline::Strong(vec![Inline::Str(
                "%x".into()
            )])])]
        );
        assert_eq!(
            blocks("**%x\n**\n\n"),
            [Block::Para(vec![Inline::Strong(Vec::new())])]
        );
        assert_eq!(blocks("%x\n\n"), []);
    }

    #[test]
    fn macros_expand_only_lower_case_names() {
        assert_eq!(
            blocks("%%date %%DATE %%infile(x)\n\n"),
            [Block::Para(vec![
                Inline::Str("2000-01-02".into()),
                Inline::Space,
                Inline::Str("in.t2t".into()),
            ])]
        );
    }
}
