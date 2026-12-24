//! Vimwiki block and inline rules.
//!
//! This is a backtracking recursive-descent parser that mirrors the rule
//! order and recovery behavior of Pandoc 3.14's vimwiki reader. Every rule
//! restores the cursor (and the undo-logged metadata/identifier state) when
//! it fails, which corresponds to Parsec `try`. The few places where Pandoc
//! relies on a *partially* matched terminator aborting the enclosing rule
//! (Parsec `string` consuming before failing inside `manyTill`) are modeled
//! with [`End::Abort`].

use super::inlines::{cat, plain, stringify, trim};
use super::uri;
use crate::common::closing::{AddressFree, LastMarks, MarkPlaces};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use std::collections::VecDeque;

const SPECIAL_CHARS: &str = "=*-#[]_~{}`$|:%^,";
/// Bound on rule recursion so adversarial input fails cleanly instead of
/// exhausting the stack.
const MAX_DEPTH: usize = 400;

/// Haskell `Data.Char.isSpace`.
pub(super) fn is_haskell_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t'..='\r' | '\u{a0}')
        || (ch > '\u{377}'
            && matches!(
                ch,
                '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
            ))
}

fn is_special(ch: char) -> bool {
    SPECIAL_CHARS.contains(ch)
}

fn is_space_char(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

fn in_space_chars(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n')
}

/// Which soft line-break rule an `inline` uses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Endline {
    /// Paragraph text (`endlineP`).
    Para,
    /// Block quote text (`endlineBQ`).
    BlockQuote,
    /// List item text (`endlineML`).
    List,
    /// Single-line contexts (`inline'`): no breaks or comment lines.
    None,
}

/// Result of a `manyTill` terminator.
enum End {
    Matched,
    NoMatch,
    /// The terminator consumed input before failing; the enclosing rule fails.
    Abort,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Bullet,
    Ordered,
}

type InlineRule = fn(&mut Parser) -> Option<Vec<Inline>>;

#[derive(Clone, Copy)]
struct Mark {
    pos: usize,
    meta: usize,
    ids: usize,
}

pub(super) struct Parsed {
    pub blocks: Vec<Block>,
    pub meta: Vec<(String, Vec<Inline>)>,
}

pub(super) struct Parser {
    chars: Vec<char>,
    pos: usize,
    /// Placeholder metadata in source order; the first entry for a key wins.
    meta: Vec<(String, Vec<Inline>)>,
    /// Header identifiers registered so far.
    ids: Vec<String>,
    auto_identifiers: bool,
    depth: usize,
    too_deep: bool,
    /// Rule attempts left. Unclosed markup makes the reference grammar
    /// exponential; it does not finish on such input.
    steps_left: u64,
    address_free: AddressFree,
    closings: LastMarks,
    marks: MarkPlaces,
}

/// List items, to which each rule adds its own at the front.
type Items = VecDeque<Vec<Block>>;

impl Parser {
    pub(super) fn new(source: &str, auto_identifiers: bool) -> Self {
        Self {
            chars: source.chars().collect(),
            pos: 0,
            meta: Vec::new(),
            ids: Vec::new(),
            auto_identifiers,
            depth: 0,
            too_deep: false,
            steps_left: 2_000_000 + 1_000 * source.len() as u64,
            address_free: AddressFree::default(),
            closings: LastMarks::default(),
            marks: MarkPlaces::default(),
        }
    }

    /// `many block`, `spaces`, `eof`.
    pub(super) fn parse(mut self) -> Result<Parsed, String> {
        let mut blocks = Vec::new();
        while let Some(parsed) = self.block() {
            blocks.extend(parsed);
            if self.too_deep || self.steps_left == 0 {
                break;
            }
        }
        if self.steps_left == 0 {
            return Err("the source needs too much backtracking".into());
        }
        if self.too_deep {
            return Err(format!("nesting exceeds the limit of {MAX_DEPTH}"));
        }
        while self.peek().is_some_and(is_haskell_space) {
            self.pos += 1;
        }
        if self.pos < self.chars.len() {
            return Err(format!("unexpected input at character {}", self.pos + 1));
        }
        Ok(Parsed {
            blocks,
            meta: self.meta,
        })
    }

    // ----- cursor and backtracking primitives -----

    fn mark(&self) -> Mark {
        Mark {
            pos: self.pos,
            meta: self.meta.len(),
            ids: self.ids.len(),
        }
    }

    fn reset(&mut self, mark: Mark) {
        self.pos = mark.pos;
        self.meta.truncate(mark.meta);
        self.ids.truncate(mark.ids);
    }

    /// Parsec `try`: run `rule`, restoring all state on failure.
    fn attempt<T>(&mut self, rule: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let mark = self.mark();
        if self.depth >= MAX_DEPTH {
            self.too_deep = true;
            return None;
        }
        self.steps_left = self.steps_left.saturating_sub(1);
        if self.steps_left == 0 {
            return None;
        }
        self.depth += 1;
        let result = rule(self);
        self.depth -= 1;
        if result.is_none() {
            self.reset(mark);
        }
        result
    }

    /// Parsec `lookAhead`: run `rule` and always restore state.
    fn look<T>(&mut self, rule: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let mark = self.mark();
        let result = self.attempt(rule);
        self.reset(mark);
        result
    }

    fn not_followed_by<T>(&mut self, rule: impl FnOnce(&mut Self) -> Option<T>) -> bool {
        self.look(rule).is_none()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_if(&mut self, predicate: impl Fn(char) -> bool) -> Option<char> {
        let ch = self.peek().filter(|ch| predicate(*ch))?;
        self.pos += 1;
        Some(ch)
    }

    /// Atomic string match.
    fn eat_str(&mut self, text: &str) -> bool {
        let count = text.chars().count();
        if self.chars[self.pos.min(self.chars.len())..]
            .iter()
            .take(count)
            .copied()
            .eq(text.chars())
        {
            self.pos += count;
            true
        } else {
            false
        }
    }

    /// Parsec `string` used as a `manyTill` terminator: a partial match aborts.
    fn end_str(&mut self, text: &str) -> End {
        let mut expected = text.chars();
        if expected.next() != self.peek() {
            return End::NoMatch;
        }
        if self.eat_str(text) {
            End::Matched
        } else {
            End::Abort
        }
    }

    fn many_space_chars(&mut self) -> usize {
        let start = self.pos;
        while self.peek().is_some_and(is_space_char) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn text_since(&self, start: usize) -> String {
        self.chars[start..self.pos].iter().collect()
    }

    // ----- blocks -----

    fn block(&mut self) -> Option<Vec<Block>> {
        self.peek()?;
        let blank_line = self
            .attempt(|parser| {
                parser.many_space_chars();
                parser.eat('\n').then_some(())
            })
            .is_some();
        if blank_line {
            return Some(Vec::new());
        }
        if self.attempt(Self::comment).is_some() {
            return Some(Vec::new());
        }
        if let Some(blocks) = self.block_ml() {
            return Some(blocks);
        }
        if let Some(blocks) = self.attempt(Self::hrule) {
            return Some(blocks);
        }
        if let Some(blocks) = self.attempt(Self::header) {
            return Some(blocks);
        }
        if let Some(blocks) = self.attempt(Self::mixed_list) {
            return Some(blocks);
        }
        if self.attempt(Self::placeholder).is_some() {
            return Some(Vec::new());
        }
        if let Some(blocks) = self.attempt(Self::block_quote) {
            return Some(blocks);
        }
        if let Some(blocks) = self.attempt(Self::definition_list) {
            return Some(blocks);
        }
        self.attempt(Self::para)
    }

    fn block_ml(&mut self) -> Option<Vec<Block>> {
        self.attempt(Self::preformatted)
            .or_else(|| self.attempt(Self::display_math))
            .or_else(|| self.attempt(Self::table))
    }

    /// A `%%` comment line (the trailing newline is left in place).
    fn comment(&mut self) -> Option<()> {
        self.many_space_chars();
        if !self.eat_str("%%") {
            return None;
        }
        while self.peek().is_some_and(|ch| ch != '\n') {
            self.pos += 1;
        }
        Some(())
    }

    fn hrule(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("----") {
            return None;
        }
        while self.eat('-') {}
        self.eat('\n').then(|| vec![Block::HorizontalRule])
    }

    fn header(&mut self) -> Option<Vec<Block>> {
        let indent = self.many_space_chars();
        let mut level = 0;
        while self.eat('=') {
            level += 1;
        }
        if level == 0 || self.eat_if(is_space_char).is_none() || level > 6 {
            return None;
        }
        let mut contents = Vec::new();
        loop {
            let closed = self
                .attempt(|parser| {
                    parser.eat_if(is_space_char)?;
                    for _ in 0..level {
                        if !parser.eat('=') {
                            return None;
                        }
                    }
                    parser.many_space_chars();
                    parser.eat('\n').then_some(())
                })
                .is_some();
            if closed {
                break;
            }
            cat(&mut contents, self.inline(Endline::Para)?);
        }
        let contents = trim(contents);
        let identifier = self.register_header(stringify(&contents));
        let classes = if indent > 0 {
            vec!["justcenter".to_owned()]
        } else {
            Vec::new()
        };
        Some(vec![Block::Header(
            level,
            Attr {
                identifier,
                classes,
                key_values: Vec::new(),
            },
            contents,
        )])
    }

    /// Pandoc's `registerHeader`: explicit identifiers are kept (duplicates
    /// included); an empty one is generated when `auto_identifiers` is on.
    fn register_header(&mut self, identifier: String) -> String {
        if identifier.is_empty() {
            if !self.auto_identifiers {
                return identifier;
            }
            let base = "section";
            let unique = if self.ids.iter().any(|id| id == base) {
                (1..=60000)
                    .map(|n| format!("{base}-{n}"))
                    .find(|candidate| !self.ids.contains(candidate))
                    .unwrap_or_else(|| base.to_owned())
            } else {
                base.to_owned()
            };
            self.ids.push(unique.clone());
            unique
        } else {
            self.ids.push(identifier.clone());
            identifier
        }
    }

    fn para(&mut self) -> Option<Vec<Block>> {
        let mut contents = self.inline(Endline::Para)?;
        while let Some(next) = self.inline(Endline::Para) {
            cat(&mut contents, next);
        }
        let contents = trim(contents);
        Some(if contents.is_empty() {
            Vec::new()
        } else {
            vec![Block::Para(contents)]
        })
    }

    fn block_quote(&mut self) -> Option<Vec<Block>> {
        if !self.eat_str("    ") {
            return None;
        }
        let mut contents = self.inline(Endline::BlockQuote)?;
        while let Some(next) = self.inline(Endline::BlockQuote) {
            cat(&mut contents, next);
        }
        let contents = trim(contents);
        Some(if contents.is_empty() {
            Vec::new()
        } else {
            vec![Block::BlockQuote(vec![Block::Plain(contents)])]
        })
    }

    // ----- placeholders (metadata) -----

    fn placeholder(&mut self) -> Option<()> {
        self.attempt(|parser| parser.metadata_placeholder("title"))
            .or_else(|| self.attempt(|parser| parser.metadata_placeholder("date")))
            .or_else(|| {
                self.attempt(|parser| {
                    parser.many_space_chars();
                    if !parser.eat_str("%nohtml") {
                        return None;
                    }
                    parser.many_space_chars();
                    (parser.peek() == Some('\n')).then_some(())
                })
            })
            .or_else(|| {
                self.attempt(|parser| {
                    parser.many_space_chars();
                    if !parser.eat_str("%template") {
                        return None;
                    }
                    while parser.peek().is_some_and(|ch| ch != '\n') {
                        parser.pos += 1;
                    }
                    (parser.peek() == Some('\n')).then_some(())
                })
            })
    }

    fn metadata_placeholder(&mut self, name: &str) -> Option<()> {
        self.many_space_chars();
        if !self.eat('%') || !self.eat_str(name) || self.eat_if(is_space_char).is_none() {
            return None;
        }
        let mut contents = Vec::new();
        while self.peek() != Some('\n') {
            cat(&mut contents, self.inline(Endline::Para)?);
        }
        self.meta.push((name.to_owned(), trim(contents)));
        Some(())
    }

    // ----- preformatted text and display math -----

    fn preformatted(&mut self) -> Option<Vec<Block>> {
        self.many_space_chars();
        if !self.eat_str("{{{") {
            return None;
        }
        let attr_start = self.pos;
        while self.peek().is_some_and(|ch| ch != '\n') {
            self.pos += 1;
        }
        let attr_text = self.text_since(attr_start);
        if self.peek() != Some('\n') {
            return None;
        }
        let contents = self.until_fence("}}}")?;
        let contents = contents.strip_prefix('\n').unwrap_or(&contents).to_owned();
        Some(vec![Block::CodeBlock(make_attr(&attr_text), contents)])
    }

    /// `manyTill anyChar (try (newline >> many spaceChar >> fence >> many spaceChar >> newline))`.
    fn until_fence(&mut self, fence: &str) -> Option<String> {
        let start = self.pos;
        loop {
            let end = self.pos;
            let closed = self
                .attempt(|parser| {
                    if !parser.eat('\n') {
                        return None;
                    }
                    parser.many_space_chars();
                    if !parser.eat_str(fence) {
                        return None;
                    }
                    parser.many_space_chars();
                    parser.eat('\n').then_some(())
                })
                .is_some();
            if closed {
                return Some(self.chars[start..end].iter().collect());
            }
            self.peek()?;
            self.pos += 1;
        }
    }

    fn display_math(&mut self) -> Option<Vec<Block>> {
        self.many_space_chars();
        if !self.eat_str("{{$") {
            return None;
        }
        let tag = self.attempt(Self::math_tag).unwrap_or_default();
        while self.peek().is_some_and(is_haskell_space) {
            self.pos += 1;
        }
        let contents = self.until_fence("}}$")?;
        let contents = if tag.is_empty() {
            contents
        } else {
            format!("\\begin{{{tag}}}\n{contents}\n\\end{{{tag}}}")
        };
        Some(vec![Block::Para(vec![Inline::Math(
            MathType::DisplayMath,
            contents,
        )])])
    }

    fn math_tag(&mut self) -> Option<String> {
        let name = self.look(|parser| {
            if !parser.eat('%') {
                return None;
            }
            let start = parser.pos;
            loop {
                let end = parser.pos;
                let closed = parser
                    .attempt(|parser| {
                        if !parser.eat('%') {
                            return None;
                        }
                        while parser
                            .peek()
                            .is_some_and(|ch| ch != '%' && !in_space_chars(ch))
                        {
                            parser.pos += 1;
                        }
                        parser.eat_if(is_haskell_space).map(|_| ())
                    })
                    .is_some();
                if closed {
                    return Some(parser.chars[start..end].iter().collect::<String>());
                }
                parser.eat_if(|ch| !in_space_chars(ch))?;
            }
        })?;
        if !self.eat('%') || !self.eat_str(&name) || !self.eat('%') {
            return None;
        }
        Some(
            match name.as_str() {
                "equation" | "equation*" => "",
                "gather" | "gather*" | "multline" | "multline*" => "gathered",
                "eqnarray" | "eqnarray*" | "align" | "align*" | "alignat" | "alignat*" => "aligned",
                other => other,
            }
            .to_owned(),
        )
    }

    // ----- lists -----

    fn list_start(&mut self) -> Option<(usize, ListKind)> {
        let indent = self.many_space_chars();
        let kind = if self.eat('*') || self.eat('-') {
            ListKind::Bullet
        } else if self.ordered_list_marker() {
            ListKind::Ordered
        } else {
            return None;
        };
        self.eat_if(is_space_char)?;
        Some((indent, kind))
    }

    fn ordered_list_marker(&mut self) -> bool {
        let decimal = |parser: &mut Self| {
            let start = parser.pos;
            while parser.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                parser.pos += 1;
            }
            parser.pos > start
        };
        let markers: [&dyn Fn(&mut Self) -> bool; 6] = [
            &|parser| decimal(parser) && parser.eat('.'),
            &|parser| decimal(parser) && parser.eat(')'),
            &|parser| parser.roman_numeral(false) && parser.eat(')'),
            &|parser| parser.roman_numeral(true) && parser.eat(')'),
            &|parser| parser.eat_if(|ch| ch.is_ascii_lowercase()).is_some() && parser.eat(')'),
            &|parser| parser.eat_if(|ch| ch.is_ascii_uppercase()).is_some() && parser.eat(')'),
        ];
        for marker in markers {
            if self
                .attempt(|parser| marker(parser).then_some(()))
                .is_some()
            {
                return true;
            }
        }
        self.eat('#')
    }

    /// Pandoc's `romanNumeral`; succeeds only for a nonzero value.
    fn roman_numeral(&mut self, upper: bool) -> bool {
        let letter = |ch: char| {
            if upper { ch } else { ch.to_ascii_lowercase() }
        };
        let (one, five, ten, fifty, hundred, five_hundred, thousand) = (
            letter('I'),
            letter('V'),
            letter('X'),
            letter('L'),
            letter('C'),
            letter('D'),
            letter('M'),
        );
        if !self.peek().is_some_and(|ch| {
            [one, five, ten, fifty, hundred, five_hundred, thousand].contains(&ch)
        }) {
            return false;
        }
        let mut total = 0;
        let pair = |parser: &mut Self, first: char, second: char| {
            parser
                .attempt(|parser| (parser.eat(first) && parser.eat(second)).then_some(()))
                .is_some()
        };
        while self.eat(thousand) {
            total += 1000;
        }
        if pair(self, hundred, thousand) {
            total += 900;
        }
        if self.eat(five_hundred) {
            total += 500;
        }
        if pair(self, hundred, five_hundred) {
            total += 400;
        }
        while self.eat(hundred) {
            total += 100;
        }
        if pair(self, ten, hundred) {
            total += 90;
        }
        if self.eat(fifty) {
            total += 50;
        }
        if pair(self, ten, fifty) {
            total += 40;
        }
        while self.eat(ten) {
            total += 10;
        }
        if pair(self, one, ten) {
            total += 9;
        }
        if self.eat(five) {
            total += 5;
        }
        if pair(self, one, five) {
            total += 4;
        }
        while self.eat(one) {
            total += 1;
        }
        total > 0
    }

    fn mixed_list(&mut self) -> Option<Vec<Block>> {
        let (mut lists, _) = self.mixed_list_level(-1)?;
        lists.pop_front()
    }

    /// Pandoc's `mixedList'`: returns sibling items (or one wrapped list when
    /// the level is deeper than `previous`) and the indentation where it stopped.
    ///
    /// Pandoc recurses once per sibling item; the recursion is run on an
    /// explicit heap stack so long lists cannot exhaust the native stack.
    /// `L(p)`: parse an item at indentation `c >= p`, then `S = L(c)`; when
    /// `S` stopped at `l >= c`, also `T = L(l)`; items are
    /// `combineList item S ++ T`, wrapped in a list when `c > p`.
    fn mixed_list_level(&mut self, previous: i64) -> Option<(Items, i64)> {
        struct Frame {
            previous: i64,
            current: i64,
            kind: Option<ListKind>,
            line: Vec<Block>,
            sub_list: Option<Items>,
        }
        let mut frames: Vec<Frame> = Vec::new();
        let mut call = Some(previous);
        let mut returned: (Items, i64) = (Items::new(), -1);
        loop {
            if let Some(previous) = call.take() {
                let (current, kind) = self
                    .look(Self::list_start)
                    .map_or((-1, None), |(indent, kind)| (indent as i64, Some(kind)));
                if current < previous {
                    returned = (Items::new(), current);
                } else {
                    self.attempt(Self::list_start)?;
                    let line = self.attempt(Self::list_item_content)?;
                    frames.push(Frame {
                        previous,
                        current,
                        kind,
                        line,
                        sub_list: None,
                    });
                    call = Some(current);
                    continue;
                }
            }
            let Some(frame) = frames.last_mut() else {
                return Some(returned);
            };
            let (items, end) = match frame.sub_list.take() {
                None => {
                    let (sub_list, low) = std::mem::take(&mut returned);
                    if low >= frame.current {
                        frame.sub_list = Some(sub_list);
                        call = Some(low);
                        continue;
                    }
                    (combine_list(std::mem::take(&mut frame.line), sub_list), low)
                }
                Some(sub_list) => {
                    let (same_level, end) = std::mem::take(&mut returned);
                    let items = combine_list(std::mem::take(&mut frame.line), sub_list);
                    (joined(items, same_level), end)
                }
            };
            let frame = frames.pop().expect("a frame is active");
            returned = if frame.current > frame.previous {
                let list = match frame.kind {
                    Some(ListKind::Ordered) => Block::OrderedList(
                        ListAttributes {
                            start: 1,
                            style: ListNumberStyle::DefaultStyle,
                            delimiter: ListNumberDelimiter::DefaultDelim,
                        },
                        items.into(),
                    ),
                    _ => Block::BulletList(items.into()),
                };
                (Items::from([vec![list]]), end)
            } else {
                (items, end)
            };
        }
    }

    fn list_item_content(&mut self) -> Option<Vec<Block>> {
        let marker = self.attempt(Self::list_todo_marker).unwrap_or_default();
        let mut blocks = self.plain_inline_ml_with(marker)?;
        loop {
            let next = self
                .attempt(Self::blocks_then_inline)
                .or_else(|| self.block_ml());
            match next {
                Some(more) => blocks.extend(more),
                None => break,
            }
        }
        Some(blocks)
    }

    /// Nested blocks followed by exactly one continuation text run; a line
    /// that would end that run (a header, a definition marker, …) ends the item.
    fn blocks_then_inline(&mut self) -> Option<Vec<Block>> {
        let mut blocks = self.block_ml()?;
        while let Some(more) = self.block_ml() {
            blocks.extend(more);
        }
        blocks.extend(self.attempt(Self::plain_inline_ml)?);
        Some(blocks)
    }

    fn plain_inline_ml(&mut self) -> Option<Vec<Block>> {
        if !self.not_followed_by(Self::list_start) {
            return None;
        }
        self.eat_if(is_space_char)?;
        self.plain_inline_ml_with(Vec::new())
    }

    fn plain_inline_ml_with(&mut self, lead: Vec<Inline>) -> Option<Vec<Block>> {
        let mut contents = lead;
        while let Some(next) = self.inline(Endline::List) {
            cat(&mut contents, next);
        }
        if !self.eat('\n') {
            return None;
        }
        Some(plain(trim(contents)))
    }

    fn list_todo_marker(&mut self) -> Option<Vec<Inline>> {
        self.many_space_chars();
        if !self.eat('[') {
            return None;
        }
        let state = self.eat_if(|ch| " .oOX-".contains(ch))?;
        if !self.eat(']') || self.eat_if(is_space_char).is_none() {
            return None;
        }
        let class = match state {
            ' ' => "done0",
            '.' => "done1",
            'o' => "done2",
            'O' => "done3",
            'X' => "done4",
            _ => "rejected",
        };
        Some(vec![Inline::Span(
            Attr {
                identifier: String::new(),
                classes: vec![class.to_owned()],
                key_values: Vec::new(),
            },
            Vec::new(),
        )])
    }

    // ----- definition lists -----

    fn definition_list(&mut self) -> Option<Vec<Block>> {
        let mut items = Vec::new();
        loop {
            let item = self
                .attempt(|parser| {
                    let term = parser.attempt(Self::definition_term)?;
                    let mut definitions = Vec::new();
                    while let Some(definition) = parser.attempt(Self::definition_def) {
                        definitions.push(definition);
                    }
                    Some((term, definitions))
                })
                .or_else(|| {
                    self.attempt(|parser| {
                        let mut definitions = vec![parser.attempt(Self::definition_def)?];
                        while let Some(definition) = parser.attempt(Self::definition_def) {
                            definitions.push(definition);
                        }
                        Some((Vec::new(), definitions))
                    })
                });
            match item {
                Some(item) => items.push(item),
                None => break,
            }
        }
        (!items.is_empty()).then(|| vec![Block::DefinitionList(items)])
    }

    fn definition_def(&mut self) -> Option<Vec<Block>> {
        if !self.not_followed_by(Self::definition_term) {
            return None;
        }
        self.many_space_chars();
        if self
            .attempt(|parser| (parser.eat_str("::") && parser.eat('\n')).then_some(()))
            .is_some()
        {
            return Some(Vec::new());
        }
        self.attempt(|parser| {
            if !parser.eat_str("::") || parser.eat_if(is_space_char).is_none() {
                return None;
            }
            let mut contents = Vec::new();
            while let Some(next) = parser.inline(Endline::None) {
                cat(&mut contents, next);
            }
            parser.eat('\n');
            Some(plain(trim(contents)))
        })
    }

    fn definition_term(&mut self) -> Option<Vec<Inline>> {
        let term = self
            .attempt(|parser| {
                parser.inlines_until(Endline::None, |parser| {
                    let matched = parser
                        .attempt(|parser| (parser.eat_str("::") && parser.eat('\n')).then_some(()))
                        .is_some();
                    if matched { End::Matched } else { End::NoMatch }
                })
            })
            .or_else(|| {
                self.attempt(|parser| {
                    parser.inlines_until(Endline::None, |parser| {
                        let at_marker = parser
                            .look(|parser| {
                                parser.def_marker_m()?;
                                parser.not_followed_by(Self::has_def_marker_m).then_some(())
                            })
                            .is_some();
                        if at_marker {
                            End::Matched
                        } else {
                            End::NoMatch
                        }
                    })
                })
            })?;
        // A term must have visible text: `{{img.png}}:: x` is not a term.
        let term = trim(term);
        (!stringify(&term).is_empty()).then_some(term)
    }

    fn def_marker_m(&mut self) -> Option<()> {
        (self.eat_str("::") && self.eat_if(is_space_char).is_some()).then_some(())
    }

    fn has_def_marker_m(&mut self) -> Option<()> {
        loop {
            if self.attempt(Self::def_marker_m).is_some() {
                return Some(());
            }
            self.eat_if(|ch| ch != '\n')?;
        }
    }

    /// `manyTill (noneOf "\n") (string "::" >> oneOf spaceChars)`.
    fn has_def_marker(&mut self) -> Option<()> {
        loop {
            match self.end_str("::") {
                End::Matched => {
                    return self.eat_if(in_space_chars).map(|_| ());
                }
                End::Abort => return None,
                End::NoMatch => {}
            }
            self.eat_if(|ch| ch != '\n')?;
        }
    }

    // ----- tables -----

    fn table(&mut self) -> Option<Vec<Block>> {
        let indented = self.peek().is_some_and(is_space_char);
        let (header, rows) = self
            .attempt(|parser| {
                let header = parser.attempt(Self::table_row)?;
                parser.attempt(Self::table_header_separator)?;
                while parser.attempt(Self::table_header_separator).is_some() {}
                let mut rows = Vec::new();
                while let Some(row) = parser.attempt(Self::table_row) {
                    rows.push(row);
                }
                Some((header, rows))
            })
            .or_else(|| {
                self.attempt(|parser| {
                    let mut rows = vec![parser.attempt(Self::table_row)?];
                    while let Some(row) = parser.attempt(Self::table_row) {
                        rows.push(row);
                    }
                    Some((vec![Vec::new(); rows[0].len()], rows))
                })
            })?;
        let table = simple_table(header, rows);
        Some(if indented {
            vec![Block::Div(
                Attr {
                    identifier: String::new(),
                    classes: vec!["center".to_owned()],
                    key_values: Vec::new(),
                },
                vec![table],
            )]
        } else {
            vec![table]
        })
    }

    fn table_header_separator(&mut self) -> Option<()> {
        self.many_space_chars();
        if !self.eat('|') {
            return None;
        }
        let mut groups = 0;
        while self
            .attempt(|parser| {
                let start = parser.pos;
                while parser.eat('-') {}
                (parser.pos > start && parser.eat('|')).then_some(())
            })
            .is_some()
        {
            groups += 1;
        }
        if groups == 0 {
            return None;
        }
        self.many_space_chars();
        self.eat('\n').then_some(())
    }

    fn table_row(&mut self) -> Option<Vec<Vec<Block>>> {
        self.many_space_chars();
        if !self.eat('|') {
            return None;
        }
        let rest = self.look(|parser| {
            let start = parser.pos;
            loop {
                let end = parser.pos;
                let closed = parser
                    .attempt(|parser| {
                        if !parser.eat('|') {
                            return None;
                        }
                        parser.many_space_chars();
                        parser.eat('\n').then_some(())
                    })
                    .is_some();
                if closed {
                    return Some(parser.chars[start..end].iter().collect::<String>());
                }
                parser.peek()?;
                parser.pos += 1;
            }
        })?;
        if format!("|{rest}|").contains("||") {
            return None;
        }
        let mut cells = Vec::new();
        while let Some(cell) = self.attempt(|parser| {
            let mut contents = Vec::new();
            while !parser.eat('|') {
                cat(&mut contents, parser.inline(Endline::None)?);
            }
            Some(plain(trim(contents)))
        }) {
            cells.push(cell);
        }
        self.many_space_chars();
        self.eat('\n').then_some(cells)
    }

    // ----- inlines -----

    fn inline(&mut self, endline: Endline) -> Option<Vec<Inline>> {
        if self.too_deep {
            return None;
        }
        if let Some(space) = self.whitespace(endline) {
            return Some(space);
        }
        self.attempt(|parser| parser.inline_rule())
    }

    fn whitespace(&mut self, endline: Endline) -> Option<Vec<Inline>> {
        if self.many_space_chars() > 0 {
            return Some(vec![Inline::Space]);
        }
        if endline == Endline::None || self.peek() != Some('\n') {
            return None;
        }
        let comment_line = self
            .attempt(|parser| {
                parser.eat('\n');
                parser
                    .attempt(Self::comment)
                    .or_else(|| parser.attempt(Self::placeholder))
            })
            .is_some();
        if comment_line {
            return Some(vec![Inline::Space]);
        }
        self.attempt(|parser| parser.endline(endline))
            .map(|()| vec![Inline::SoftBreak])
    }

    fn endline(&mut self, endline: Endline) -> Option<()> {
        if !self.eat('\n') || !self.soft_break_allowed() {
            return None;
        }
        match endline {
            Endline::Para => self.not_followed_by(Self::block_quote).then_some(()),
            Endline::BlockQuote => self.eat_str("    ").then_some(()),
            Endline::List => (self.many_space_chars() > 0).then_some(()),
            Endline::None => None,
        }
    }

    /// `nFBTTBSB`: lines that start a new block end the soft-broken text.
    fn soft_break_allowed(&mut self) -> bool {
        self.peek() != Some('\n')
            && self.not_followed_by(Self::hrule)
            && self.not_followed_by(Self::table_row)
            && self.not_followed_by(Self::header)
            && self.not_followed_by(Self::list_start)
            && self.not_followed_by(Self::preformatted)
            && self.not_followed_by(Self::display_math)
            && self.not_followed_by(Self::has_def_marker)
    }

    fn inline_rule(&mut self) -> Option<Vec<Inline>> {
        let ch = self.peek()?;
        if let Some(link) = self.bare_url() {
            return Some(link);
        }
        if self.eat_str("TODO:") {
            return Some(vec![Inline::Span(
                Attr {
                    identifier: String::new(),
                    classes: vec!["todo".to_owned()],
                    key_values: Vec::new(),
                },
                vec![Inline::Str("TODO:".to_owned())],
            )]);
        }
        if !is_special(ch) && !in_space_chars(ch) {
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|ch| !is_special(ch) && !in_space_chars(ch))
            {
                self.pos += 1;
            }
            return Some(vec![Inline::Str(self.text_since(start))]);
        }
        let rules: [InlineRule; 10] = [
            Self::strong,
            Self::emph,
            Self::strikeout,
            Self::code,
            Self::link,
            Self::image,
            Self::inline_math,
            Self::tag,
            Self::superscript,
            Self::subscript,
        ];
        for rule in rules {
            if let Some(inlines) = self.attempt(rule) {
                return Some(inlines);
            }
        }
        if is_special(ch) {
            self.pos += 1;
            return Some(vec![Inline::Str(ch.to_string())]);
        }
        None
    }

    fn bare_url(&mut self) -> Option<Vec<Inline>> {
        let rest = &self.chars[self.pos..];
        let found = uri::bare_uri(rest).or_else(|| {
            if !self.address_free.allows(0, self.pos) {
                return None;
            }
            let address = uri::email_address(rest);
            if address.is_none()
                && let Some(length) = uri::email_words(rest)
            {
                self.address_free.exclude(0, self.pos, self.pos + length);
            }
            address
        });
        let (length, original, target) = found?;
        self.pos += length;
        Some(vec![Inline::Link(
            Attr::empty(),
            vec![Inline::Str(original)],
            Target {
                url: target,
                title: String::new(),
            },
        )])
    }

    /// `manyTill p end` over inlines, honoring aborting terminators.
    fn inlines_until(
        &mut self,
        endline: Endline,
        mut end: impl FnMut(&mut Self) -> End,
    ) -> Option<Vec<Inline>> {
        let mut contents = Vec::new();
        loop {
            match end(self) {
                End::Matched => return Some(contents),
                End::Abort => return None,
                End::NoMatch => {}
            }
            cat(&mut contents, self.inline(endline)?);
        }
    }

    /// `many1Till p end`: the terminator may not match first.
    fn inlines_until1(
        &mut self,
        endline: Endline,
        mut end: impl FnMut(&mut Self) -> End,
    ) -> Option<Vec<Inline>> {
        let at_end = self
            .look(|parser| matches!(end(parser), End::Matched).then_some(()))
            .is_some();
        if at_end {
            return None;
        }
        let mut contents = self.inline(endline)?;
        cat(&mut contents, self.inlines_until(endline, end)?);
        Some(contents)
    }

    /// Shared `*strong*` / `_emph_` delimiter rule: nonempty single-line
    /// content that neither starts nor ends with a space, closed by a
    /// delimiter that is not followed by an alphanumeric character.
    fn delimited(&mut self, delimiter: char) -> Option<Vec<Inline>> {
        if !self.eat(delimiter) {
            return None;
        }
        let contents = self.inlines_until1(Endline::None, |parser| {
            if parser.peek() == Some(delimiter)
                && !parser.peek_at(1).is_some_and(char::is_alphanumeric)
            {
                parser.pos += 1;
                End::Matched
            } else {
                End::NoMatch
            }
        })?;
        if matches!(contents.first(), Some(Inline::Space))
            || matches!(contents.last(), Some(Inline::Space))
        {
            return None;
        }
        Some(contents)
    }

    fn strong(&mut self) -> Option<Vec<Inline>> {
        let contents = self.delimited('*')?;
        Some(vec![
            Inline::Span(
                Attr {
                    identifier: stringify(&contents),
                    classes: Vec::new(),
                    key_values: Vec::new(),
                },
                Vec::new(),
            ),
            Inline::Strong(contents),
        ])
    }

    fn emph(&mut self) -> Option<Vec<Inline>> {
        Some(vec![Inline::Emph(self.delimited('_')?)])
    }

    fn strikeout(&mut self) -> Option<Vec<Inline>> {
        if !self.eat_str("~~") {
            return None;
        }
        let contents = self.inlines_until1(Endline::None, |parser| parser.end_str("~~"))?;
        Some(vec![Inline::Strikeout(contents)])
    }

    /// `many1TillChar (noneOf "\n") (char close)`.
    fn raw_until1(&mut self, close: char) -> Option<String> {
        let start = self.pos;
        while self.peek() != Some(close) {
            self.eat_if(|ch| ch != '\n')?;
        }
        if self.pos == start {
            return None;
        }
        let text = self.text_since(start);
        self.pos += 1;
        Some(text)
    }

    fn code(&mut self) -> Option<Vec<Inline>> {
        if !self.eat('`') {
            return None;
        }
        let text = self.raw_until1('`')?;
        Some(vec![Inline::Code(Attr::empty(), text)])
    }

    fn inline_math(&mut self) -> Option<Vec<Inline>> {
        if !self.eat('$') {
            return None;
        }
        let text = self.raw_until1('$')?;
        Some(vec![Inline::Math(MathType::InlineMath, text)])
    }

    /// `manyTill anyChar (string "]]")` with the partial-match abort.
    fn raw_until_link_close(&mut self) -> Option<String> {
        let start = self.pos;
        let end = self.marks.next(&self.chars, "]", start)?;
        self.pos = end;
        self.eat_str("]]")
            .then(|| self.chars[start..end].iter().collect())
    }

    fn link(&mut self) -> Option<Vec<Inline>> {
        if !self.eat_str("[[") {
            return None;
        }
        let contents = self.look(Self::raw_until_link_close)?;
        let (url, label) = if contents.contains('|') {
            let start = self.pos;
            while !self.eat('|') {
                self.peek()?;
                self.pos += 1;
            }
            let url: String = self.chars[start..self.pos - 1].iter().collect();
            let label = self.inlines_until(Endline::Para, |parser| parser.end_str("]]"))?;
            (url, label)
        } else {
            self.raw_until_link_close()?;
            let label = vec![Inline::Str(contents.clone())];
            (contents, label)
        };
        let attr = if uri::is_uri(&url) {
            Attr::empty()
        } else {
            Attr {
                identifier: String::new(),
                classes: vec!["wikilink".to_owned()],
                key_values: Vec::new(),
            }
        };
        Some(vec![Inline::Link(
            attr,
            label,
            Target {
                url: link_target(&url),
                title: String::new(),
            },
        )])
    }

    fn image(&mut self) -> Option<Vec<Inline>> {
        if !self.closings.occurs_from(&self.chars, "}}", self.pos) || !self.eat_str("{{") {
            return None;
        }
        let content = self.look(|parser| {
            let start = parser.pos;
            loop {
                let end = parser.pos;
                if parser.eat_str("}}") {
                    return Some(parser.chars[start..end].iter().collect::<String>());
                }
                parser.eat_if(|ch| ch != '\n')?;
            }
        })?;
        let pipes = content.chars().filter(|ch| *ch == '|').count();
        let raw_until_close = |parser: &mut Self| -> Option<String> {
            let start = parser.pos;
            loop {
                let end = parser.pos;
                if parser.eat_str("}}") {
                    return Some(parser.chars[start..end].iter().collect());
                }
                parser.peek()?;
                parser.pos += 1;
            }
        };
        let raw_until_pipe = |parser: &mut Self| -> Option<String> {
            let start = parser.pos;
            while !parser.eat('|') {
                parser.peek()?;
                parser.pos += 1;
            }
            Some(parser.chars[start..parser.pos - 1].iter().collect())
        };
        let close_end = |parser: &mut Self| {
            if parser.eat_str("}}") {
                End::Matched
            } else {
                End::NoMatch
            }
        };
        let pipe_end = |parser: &mut Self| {
            if parser.eat('|') {
                End::Matched
            } else {
                End::NoMatch
            }
        };
        let (url, alt, attr) = match pipes {
            0 => (
                raw_until_close(self)?,
                vec![Inline::Str(String::new())],
                Attr::empty(),
            ),
            1 => {
                let url = raw_until_pipe(self)?;
                let alt = self.inlines_until(Endline::Para, close_end)?;
                (url, alt, Attr::empty())
            }
            2 => {
                let url = raw_until_pipe(self)?;
                let alt = self.inlines_until(Endline::Para, pipe_end)?;
                let attr_text = raw_until_close(self)?;
                (url, alt, make_attr(&attr_text))
            }
            _ => {
                let url = raw_until_pipe(self)?;
                let alt = self.inlines_until(Endline::Para, pipe_end)?;
                let attr_text = raw_until_pipe(self)?;
                raw_until_close(self)?;
                (url, alt, make_attr(&attr_text))
            }
        };
        Some(vec![Inline::Image(
            attr,
            alt,
            Target {
                url: local_target(&url),
                title: String::new(),
            },
        )])
    }

    fn tag(&mut self) -> Option<Vec<Inline>> {
        if !self.eat(':') {
            return None;
        }
        let start = self.pos;
        loop {
            let end = self.pos;
            let closed = self
                .attempt(|parser| {
                    if !parser.eat(':') {
                        return None;
                    }
                    parser.peek().filter(|ch| is_haskell_space(*ch)).map(|_| ())
                })
                .is_some();
            if closed {
                let text: String = self.chars[start..end].iter().collect();
                if format!(":{text}:").contains("::") {
                    return None;
                }
                let mut inlines = Vec::new();
                for (index, name) in split_text_by(&text, |ch| ch == ':').into_iter().enumerate() {
                    if index > 0 {
                        inlines.push(Inline::Space);
                    }
                    inlines.push(Inline::Span(
                        Attr {
                            identifier: format!("-{name}"),
                            classes: Vec::new(),
                            key_values: Vec::new(),
                        },
                        vec![Inline::Str(String::new())],
                    ));
                    inlines.push(Inline::Span(
                        Attr {
                            identifier: name.clone(),
                            classes: vec!["tag".to_owned()],
                            key_values: Vec::new(),
                        },
                        vec![Inline::Str(name)],
                    ));
                }
                return Some(inlines);
            }
            self.eat_if(|ch| !in_space_chars(ch))?;
        }
    }

    fn superscript(&mut self) -> Option<Vec<Inline>> {
        if !self.eat('^') {
            return None;
        }
        let contents = self.inlines_until1(Endline::None, |parser| {
            if parser.eat('^') {
                End::Matched
            } else {
                End::NoMatch
            }
        })?;
        Some(vec![Inline::Superscript(contents)])
    }

    fn subscript(&mut self) -> Option<Vec<Inline>> {
        if !self.eat_str(",,") {
            return None;
        }
        let contents = self.inlines_until1(Endline::None, |parser| {
            if parser.eat_str(",,") {
                End::Matched
            } else {
                End::NoMatch
            }
        })?;
        Some(vec![Inline::Subscript(contents)])
    }
}

/// Pandoc's `combineList`: a single nested list following an item's first
/// line is folded into that item.
fn combine_list(line: Vec<Block>, mut sub_list: Items) -> Items {
    if let Some([Block::BulletList(_) | Block::OrderedList(_, _)]) =
        sub_list.front().map(Vec::as_slice)
        && sub_list.len() == 1
    {
        let mut item = line;
        item.extend(sub_list.into_iter().flatten());
        return Items::from([item]);
    }
    sub_list.push_front(line);
    sub_list
}

/// Both sequences in order. The shorter one moves, since the rest of a long
/// list is joined to each of its items.
fn joined(mut front: Items, mut back: Items) -> Items {
    if front.len() < back.len() {
        while let Some(item) = front.pop_back() {
            back.push_front(item);
        }
        return back;
    }
    front.extend(back);
    front
}

/// Wiki link targets: `local:` and `diary:` prefixes are rewritten before any
/// `#anchor`; everything else is kept verbatim.
fn link_target(url: &str) -> String {
    let (path, anchor) = url.split_at(url.find('#').unwrap_or(url.len()));
    let path = if path.starts_with("local:") {
        format!("file{}", &path[5..])
    } else if let Some(rest) = path.strip_prefix("diary:") {
        format!("diary/{rest}")
    } else {
        path.to_owned()
    };
    format!("{path}{anchor}")
}

fn local_target(url: &str) -> String {
    if url.starts_with("local:") {
        format!("file{}", &url[5..])
    } else {
        url.to_owned()
    }
}

/// Pandoc's `splitTextBy`: separators collapse, no trailing empty piece, and
/// a leading separator yields one empty first piece.
fn split_text_by(text: &str, is_separator: impl Fn(char) -> bool) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(&is_separator).unwrap_or(rest.len());
        pieces.push(rest[..end].to_owned());
        rest = rest[end..].trim_start_matches(&is_separator);
    }
    pieces
}

/// Attributes for `{{{` blocks and images: an optional leading syntax word,
/// then `key="value"` pairs where `id` and `class` are lifted.
fn make_attr(text: &str) -> Attr {
    let words = split_text_by(text, |ch| ch == ' ' || ch == '\t');
    let pairs: Vec<(String, String)> = words
        .iter()
        .filter_map(|word| {
            let parts = split_text_by(word, |ch| ch == '=');
            let [key, value] = parts.as_slice() else {
                return None;
            };
            (value.chars().count() >= 2 && value.starts_with('"') && value.ends_with('"'))
                .then(|| (key.clone(), value[1..value.len() - 1].to_owned()))
        })
        .collect();
    let identifier = pairs
        .iter()
        .find(|(key, _)| key == "id")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let mut classes: Vec<String> = words
        .first()
        .filter(|word| !word.contains('='))
        .cloned()
        .into_iter()
        .collect();
    if let Some((_, value)) = pairs.iter().find(|(key, _)| key == "class") {
        classes.extend(
            value
                .split(is_haskell_space)
                .filter(|word| !word.is_empty())
                .map(str::to_owned),
        );
    }
    Attr {
        identifier,
        classes,
        key_values: pairs
            .into_iter()
            .filter(|(key, _)| key != "id" && key != "class")
            .collect(),
    }
}

fn empty_cell() -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks: Vec::new(),
    }
}

fn table_row(cells: Vec<Vec<Block>>, width: usize) -> Row {
    let mut cells: Vec<Cell> = cells
        .into_iter()
        .map(|blocks| Cell {
            blocks,
            ..empty_cell()
        })
        .collect();
    cells.resize_with(crate::table_fill::row_width(cells.len(), width), empty_cell);
    Row {
        attr: Attr::empty(),
        cells,
    }
}

/// pandoc-types `simpleTable` followed by the `table` builder's row padding.
fn simple_table(header: Vec<Vec<Block>>, rows: Vec<Vec<Vec<Block>>>) -> Block {
    let width = rows
        .iter()
        .map(Vec::len)
        .chain(std::iter::once(header.len()))
        .max()
        .unwrap_or(0);
    let head_rows = if header.is_empty() {
        Vec::new()
    } else {
        vec![table_row(header, width)]
    };
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: vec![
            ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            };
            width
        ],
        head: TableHead {
            attr: Attr::empty(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: rows.into_iter().map(|row| table_row(row, width)).collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}
