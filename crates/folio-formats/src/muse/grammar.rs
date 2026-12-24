//! Muse block and inline grammar, following the observed rules of Pandoc
//! 3.14's backtracking (Parsec) Muse reader.
//!
//! Parsec only tries an alternative when the previous one failed without
//! consuming input, and only `try` rewinds a consuming failure; output and
//! hard errors depend on that rule, so every parser here reports whether it
//! failed after consuming ([`Fail::Consumed`]) or not ([`Fail::Empty`]).
//! [`Parser::attempt`] is `try`; [`choice!`] is `<|>`.
//!
//! Most block rules are "until" parsers: a paragraph ends where its
//! terminator, the parser for everything that follows, succeeds. Terminators
//! are passed as `&dyn Fn` values returning a dynamically shaped [`Rest`].
use super::builder::{self, Inlines, note_ref};
use super::identifiers::HeaderIdentifiers;
use crate::common::closing::{LastMarks, MarkPlaces};
use crate::tiki::identifiers::{IdentifierOptions, haskell_is_space, is_alpha_num, is_letter};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MathType, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use std::collections::VecDeque;
use std::rc::Rc;

/// Nested parser calls allowed before reading stops with an error. The
/// grammar recurses once or twice per block of a section, so this also
/// bounds the blocks between two headings (50,000 paragraphs or 100,000 list
/// items). Measured debug builds need under 5 KiB of stack per level.
pub(super) const MAX_DEPTH: usize = 100_000;

/// Parser steps allowed before reading stops with an error: ordinary text
/// takes one or two steps per character and delimiter-heavy text about ten.
/// Runs of unclosed markup make the reference grammar quadratic or worse;
/// the budget turns such input into an error instead of a stall.
const STEP_BUDGET_BASE: u64 = 5_000_000;
const STEP_BUDGET_PER_CHAR: u64 = 150;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Abort {
    TooDeep,
    TooComplex,
    /// A repetition matched without consuming input or changing state, so
    /// it would repeat forever; the reference does not terminate here.
    NoProgress,
    Internal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fail {
    /// Failed without consuming input; the next alternative may run.
    Empty,
    /// Failed after consuming input; only `try` recovers.
    Consumed,
    /// Resource limit or internal error; never recovered.
    Abort(Abort),
}

type PResult<T> = Result<T, Fail>;

/// `p1 <|> p2 <|> ...`: the first alternative that does not fail empty.
macro_rules! choice {
    ($p:ident, $($alternative:expr),+ $(,)?) => {{
        let mut result = Err(Fail::Empty);
        $(
            if matches!(result, Err(Fail::Empty)) {
                let snapshot = $p.snapshot();
                result = $alternative;
                if matches!(result, Err(Fail::Empty)) {
                    $p.restore(snapshot);
                }
            }
        )+
        result
    }};
}

struct Source {
    chars: Vec<char>,
    /// 1-based line and column of every offset, including end of input.
    positions: Vec<(u32, u32)>,
    /// Text parsed with `parseFromString` (grid-table cells).
    chunk: bool,
    closings: LastMarks,
    /// Where code can end.
    places: MarkPlaces,
}

impl Source {
    fn new(text: &str, chunk: bool) -> Rc<Self> {
        let chars: Vec<char> = text.chars().collect();
        let mut positions = Vec::with_capacity(chars.len() + 1);
        let (mut line, mut column) = (1u32, 1u32);
        for ch in &chars {
            positions.push((line, column));
            if *ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        positions.push((line, column));
        Rc::new(Self {
            chars,
            positions,
            chunk,
            closings: LastMarks::default(),
            places: MarkPlaces::default(),
        })
    }
}

/// A Parsec `SourcePos`; chunks share one source name, as in the reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PositionKey {
    chunk: bool,
    line: u32,
    column: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Env {
    in_link: bool,
    in_para: bool,
}

impl Env {
    const DEFAULT: Self = Self {
        in_link: false,
        in_para: false,
    };

    fn allow_para(self) -> Self {
        Self {
            in_para: false,
            ..self
        }
    }
}

type DefinitionItem = (Inlines, Vec<Vec<Block>>);

/// Block and item sequences grow at the front: each rule prepends its own
/// output to everything its terminator parsed, so prepending must be cheap.
type Blocks = VecDeque<Block>;
type Items = VecDeque<Vec<Block>>;

fn prepend<T>(prefix: Vec<T>, mut rest: VecDeque<T>) -> VecDeque<T> {
    for item in prefix.into_iter().rev() {
        rest.push_front(item);
    }
    rest
}

/// The value an "until" terminator produces; its shape depends on the rule
/// that installed the terminator.
enum Rest {
    Blocks(Blocks),
    Pair(Blocks, Box<Rest>),
    Items(Items, Box<Rest>),
    Definitions(VecDeque<DefinitionItem>, Box<Rest>),
}

impl Rest {
    fn into_blocks(self) -> PResult<Blocks> {
        match self {
            Self::Blocks(blocks) => Ok(blocks),
            _ => Err(Fail::Abort(Abort::Internal)),
        }
    }

    fn into_pair(self) -> PResult<(Blocks, Rest)> {
        match self {
            Self::Pair(blocks, rest) => Ok((blocks, *rest)),
            _ => Err(Fail::Abort(Abort::Internal)),
        }
    }

    fn into_items(self) -> PResult<(Items, Rest)> {
        match self {
            Self::Items(items, rest) => Ok((items, *rest)),
            _ => Err(Fail::Abort(Abort::Internal)),
        }
    }

    fn into_definitions(self) -> PResult<(VecDeque<DefinitionItem>, Rest)> {
        match self {
            Self::Definitions(items, rest) => Ok((items, *rest)),
            _ => Err(Fail::Abort(Abort::Internal)),
        }
    }
}

type End<'a> = &'a dyn Fn(&mut Parser, Env) -> PResult<Rest>;
type Stop<'a> = &'a dyn Fn(&mut Parser, Env) -> PResult<()>;

struct Snapshot {
    source: Rc<Source>,
    pos: usize,
    last_str: Option<PositionKey>,
    last_space: Option<PositionKey>,
    identifiers: usize,
    notes: usize,
    meta: usize,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Mark {
    source: *const Source,
    pos: usize,
}

pub(super) struct Parsed {
    pub(super) meta: Vec<(String, Inlines)>,
    pub(super) blocks: Vec<Block>,
    /// Note definitions in the order they were added.
    pub(super) notes: Vec<(String, Vec<Block>)>,
}

pub(super) struct Failure {
    pub(super) abort: Option<Abort>,
    pub(super) line: u32,
    pub(super) column: u32,
}

pub(super) struct Parser {
    source: Rc<Source>,
    pos: usize,
    last_str: Option<PositionKey>,
    last_space: Option<PositionKey>,
    identifiers: HeaderIdentifiers,
    notes: Vec<(String, Vec<Block>)>,
    meta: Vec<(String, Inlines)>,
    amuse: bool,
    depth: usize,
    steps: u64,
    max_steps: u64,
    /// Furthest main-input offset examined, for error positions.
    furthest: usize,
}

const IMAGE_EXTENSIONS: &[&str] = &[
    ".eps", ".gif", ".jpg", ".jpeg", ".pbm", ".png", ".tiff", ".xbm", ".xpm",
];

fn is_space_char(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

fn trim_end_white(text: &str) -> &str {
    text.trim_end_matches([' ', '\t', '\n', '\r'])
}

/// Trim one leading and one trailing newline and remove the indentation
/// shared by all lines (the reference's `unindent`).
fn unindent(text: &str) -> String {
    let text = text.strip_prefix('\n').unwrap_or(text);
    let lines: Vec<Vec<char>> = text
        .split('\n')
        .map(|line| line.chars().collect())
        .collect();
    let mut indent = 0;
    loop {
        let mut column = lines.iter().filter_map(|line| line.get(indent));
        let Some(&first) = column.next() else {
            break;
        };
        if !is_space_char(first) || column.any(|ch| *ch != first) {
            break;
        }
        indent += 1;
    }
    let joined = lines
        .iter()
        .map(|line| line.iter().skip(indent).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    match joined.strip_suffix('\n') {
        Some(stripped) => stripped.to_owned(),
        None => joined,
    }
}

fn html_attr(attributes: Vec<(String, String)>) -> Attr {
    let lookup = |key: &str| {
        attributes
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };
    Attr {
        identifier: lookup("id").unwrap_or_default(),
        classes: words(&lookup("class").unwrap_or_default()),
        key_values: attributes
            .iter()
            .filter(|(name, _)| name != "id" && name != "class")
            .cloned()
            .collect(),
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(haskell_is_space)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn simple_cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}

/// pandoc-types' `table` builder for rows of simple cells: one default
/// column per cell of the widest row, shorter rows padded with empty cells.
fn simple_table(
    caption: Vec<Block>,
    head: Option<Vec<Vec<Block>>>,
    rows: Vec<Vec<Vec<Block>>>,
) -> Block {
    let width = head
        .iter()
        .chain(rows.iter())
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    let to_row = |cells: Vec<Vec<Block>>| {
        let mut cells: Vec<Cell> = cells.into_iter().map(simple_cell).collect();
        let filled = crate::table_fill::row_width(cells.len(), width);
        cells.resize_with(filled, || simple_cell(Vec::new()));
        Row {
            attr: Attr::empty(),
            cells,
        }
    };
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: caption,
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
            rows: head.into_iter().map(to_row).collect(),
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: rows.into_iter().map(to_row).collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}

fn plain(inlines: Inlines) -> Vec<Block> {
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

enum TableElement {
    Header(Vec<Vec<Block>>),
    Body(Vec<Vec<Block>>),
    Footer(Vec<Vec<Block>>),
    Caption(Inlines),
}

impl Parser {
    pub(super) fn new(text: &str, amuse: bool, identifiers: IdentifierOptions) -> Self {
        let length = text.chars().count() as u64;
        Self {
            source: Source::new(text, false),
            pos: 0,
            last_str: None,
            last_space: None,
            identifiers: HeaderIdentifiers::new(identifiers),
            notes: Vec::new(),
            meta: Vec::new(),
            amuse,
            depth: 0,
            steps: 0,
            max_steps: STEP_BUDGET_BASE + length.saturating_mul(STEP_BUDGET_PER_CHAR),
            furthest: 0,
        }
    }

    // ----- state, positions and consumption -----

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            source: Rc::clone(&self.source),
            pos: self.pos,
            last_str: self.last_str,
            last_space: self.last_space,
            identifiers: self.identifiers.len(),
            notes: self.notes.len(),
            meta: self.meta.len(),
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.source = snapshot.source;
        self.pos = snapshot.pos;
        self.last_str = snapshot.last_str;
        self.last_space = snapshot.last_space;
        self.identifiers.truncate(snapshot.identifiers);
        self.notes.truncate(snapshot.notes);
        self.meta.truncate(snapshot.meta);
    }

    fn mark(&self) -> Mark {
        Mark {
            source: Rc::as_ptr(&self.source),
            pos: self.pos,
        }
    }

    /// Classify a failure of a sequence that started at `mark`.
    fn lift(&self, mark: Mark, fail: Fail) -> Fail {
        match fail {
            Fail::Empty if self.mark() != mark => Fail::Consumed,
            other => other,
        }
    }

    /// Parsec's `try`.
    fn attempt<T>(&mut self, parser: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let snapshot = self.snapshot();
        match parser(self) {
            Ok(value) => Ok(value),
            Err(Fail::Abort(abort)) => Err(Fail::Abort(abort)),
            Err(_) => {
                self.restore(snapshot);
                Err(Fail::Empty)
            }
        }
    }

    fn look_ahead<T>(&mut self, parser: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let snapshot = self.snapshot();
        let value = parser(self)?;
        self.restore(snapshot);
        Ok(value)
    }

    fn not_followed_by<T>(&mut self, parser: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<()> {
        let snapshot = self.snapshot();
        let result = parser(self);
        self.restore(snapshot);
        match result {
            Ok(_) => Err(Fail::Empty),
            Err(Fail::Abort(abort)) => Err(Fail::Abort(abort)),
            Err(_) => Ok(()),
        }
    }

    fn enter(&mut self) -> PResult<()> {
        if self.depth >= MAX_DEPTH {
            return Err(Fail::Abort(Abort::TooDeep));
        }
        self.tick()?;
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn tick(&mut self) -> PResult<()> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(Fail::Abort(Abort::TooComplex));
        }
        Ok(())
    }

    fn position_key(&self) -> PositionKey {
        let (line, column) = self.source.positions[self.pos];
        PositionKey {
            chunk: self.source.chunk,
            line,
            column,
        }
    }

    fn column(&self) -> usize {
        self.source.positions[self.pos].1 as usize
    }

    fn peek(&self) -> Option<char> {
        self.source.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.source.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) {
        self.pos += 1;
        if !self.source.chunk && self.pos > self.furthest {
            self.furthest = self.pos;
        }
    }

    // ----- character primitives -----

    fn satisfy(&mut self, predicate: impl Fn(char) -> bool) -> PResult<char> {
        match self.peek() {
            Some(ch) if predicate(ch) => {
                self.bump();
                Ok(ch)
            }
            _ => Err(Fail::Empty),
        }
    }

    fn char_(&mut self, expected: char) -> PResult<()> {
        self.satisfy(|ch| ch == expected).map(|_| ())
    }

    fn any_char(&mut self) -> PResult<char> {
        self.satisfy(|_| true)
    }

    /// Parsec's `string`: a mismatch after the first character fails as
    /// consumed even though the position does not move.
    fn string(&mut self, expected: &str) -> PResult<()> {
        for (index, ch) in expected.chars().enumerate() {
            if self.peek_at(index) != Some(ch) {
                return Err(if index == 0 {
                    Fail::Empty
                } else {
                    Fail::Consumed
                });
            }
        }
        for _ in expected.chars() {
            self.bump();
        }
        Ok(())
    }

    fn try_string(&mut self, expected: &str) -> PResult<()> {
        self.attempt(|p| p.string(expected))
    }

    fn eof(&mut self) -> PResult<()> {
        if self.peek().is_none() {
            Ok(())
        } else {
            Err(Fail::Empty)
        }
    }

    fn newline(&mut self) -> PResult<()> {
        self.char_('\n')
    }

    fn eol(&mut self) -> PResult<()> {
        match self.peek() {
            None => Ok(()),
            Some('\n') => {
                self.bump();
                Ok(())
            }
            Some(_) => Err(Fail::Empty),
        }
    }

    fn space_char(&mut self) -> PResult<()> {
        self.satisfy(is_space_char).map(|_| ())
    }

    fn skip_spaces(&mut self) -> usize {
        let mut count = 0;
        while self.peek().is_some_and(is_space_char) {
            self.bump();
            count += 1;
        }
        count
    }

    fn many1_spaces(&mut self) -> PResult<()> {
        if self.skip_spaces() == 0 {
            Err(Fail::Empty)
        } else {
            Ok(())
        }
    }

    /// `blankline`: optional spaces, then a newline.
    fn blankline(&mut self) -> PResult<()> {
        self.attempt(|p| {
            p.skip_spaces();
            p.newline()
        })
    }

    fn skip_blanklines(&mut self) {
        while self.blankline().is_ok() {}
    }

    /// `manyTill spaceChar eol`.
    fn spaces_till_eol(&mut self) -> PResult<()> {
        let mark = self.mark();
        self.skip_spaces();
        self.eol().map_err(|fail| self.lift(mark, fail))
    }

    /// `indentWith n` with tab stop 4 (tabs are already expanded).
    fn indent_with(&mut self, count: usize) -> PResult<()> {
        if count >= 4 {
            return self.attempt(|p| p.spaces_exactly(count));
        }
        let mark = self.mark();
        self.spaces_exactly(count)
            .map_err(|fail| self.lift(mark, fail))
    }

    fn spaces_exactly(&mut self, count: usize) -> PResult<()> {
        for _ in 0..count {
            self.char_(' ')?;
        }
        Ok(())
    }

    /// `getIndent`: skip spaces and report the column before the content.
    fn get_indent(&mut self) -> usize {
        self.skip_spaces();
        self.column() - 1
    }

    fn first_column(&self) -> PResult<()> {
        if self.column() == 1 {
            Ok(())
        } else {
            Err(Fail::Empty)
        }
    }

    fn at_start(&self) -> PResult<()> {
        if self.last_str == Some(self.position_key()) {
            Err(Fail::Empty)
        } else {
            Ok(())
        }
    }

    fn no_space_before(&self) -> PResult<()> {
        if self.last_space == Some(self.position_key()) {
            Err(Fail::Empty)
        } else {
            Ok(())
        }
    }

    // ----- generic repetition -----

    fn many_till<T, E>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> PResult<T>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Vec<T>> {
        let (items, _) = self.many_until(&mut item, &mut end)?;
        Ok(items)
    }

    fn many_until<T, E>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> PResult<T>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<(Vec<T>, E)> {
        self.gather_until(Vec::new(), Vec::push, &mut item, &mut end)
    }

    /// `many_till` for inlines. They are joined at once, since a list for
    /// each word takes several times the memory of the words.
    fn inlines_till<E>(
        &mut self,
        item: impl FnMut(&mut Self) -> PResult<Inlines>,
        end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Inlines> {
        let (inlines, _) = self.gather_until(Vec::new(), builder::append, item, end)?;
        Ok(inlines)
    }

    fn inlines1_till<E>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> PResult<Inlines>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Inlines> {
        self.not_followed_by(|p| p.attempt(&mut end))?;
        let mark = self.mark();
        let first = item(self)?;
        let (inlines, _) = self
            .gather_until(first, builder::append, item, end)
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(inlines)
    }

    /// Read items until `end` and `add` each of them to `items`.
    fn gather_until<T, A, E>(
        &mut self,
        mut items: A,
        add: impl Fn(&mut A, T),
        mut item: impl FnMut(&mut Self) -> PResult<T>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<(A, E)> {
        let mark = self.mark();
        loop {
            self.tick()?;
            let snapshot = self.snapshot();
            match end(self) {
                Ok(value) => return Ok((items, value)),
                Err(Fail::Empty) => self.restore(snapshot),
                Err(fail) => return Err(self.lift(mark, fail)),
            }
            let before = (self.mark(), self.last_str, self.last_space);
            match item(self) {
                Ok(value) => add(&mut items, value),
                Err(fail) => return Err(self.lift(mark, fail)),
            }
            if before == (self.mark(), self.last_str, self.last_space) {
                return Err(Fail::Abort(Abort::NoProgress));
            }
        }
    }

    /// Pandoc's `many1Till`: the terminator may not match first.
    fn many1_till<T, E>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> PResult<T>,
        mut end: impl FnMut(&mut Self) -> PResult<E>,
    ) -> PResult<Vec<T>> {
        self.not_followed_by(|p| p.attempt(&mut end))?;
        let mark = self.mark();
        let first = item(self)?;
        let mut rest = self
            .many_till(&mut item, &mut end)
            .map_err(|fail| self.lift(mark, fail))?;
        rest.insert(0, first);
        Ok(rest)
    }

    fn many_till_chars<E>(&mut self, end: impl FnMut(&mut Self) -> PResult<E>) -> PResult<String> {
        Ok(self.many_till(|p| p.any_char(), end)?.into_iter().collect())
    }

    // ----- document -----

    pub(super) fn document(mut self) -> Result<Parsed, Failure> {
        match self.document_inner() {
            Ok(blocks) => Ok(Parsed {
                meta: self.meta,
                blocks,
                notes: self.notes,
            }),
            Err(fail) => {
                // `parse_from_string` always restores the main input.
                let positions = &self.source.positions;
                let offset = self.furthest.min(positions.len() - 1);
                let (line, column) = positions[offset];
                Err(Failure {
                    abort: match fail {
                        Fail::Abort(abort) => Some(abort),
                        _ => None,
                    },
                    line,
                    column,
                })
            }
        }
    }

    fn document_inner(&mut self) -> PResult<Vec<Block>> {
        loop {
            let snapshot = self.snapshot();
            match self.directive() {
                Ok(()) => {}
                Err(Fail::Empty) => {
                    self.restore(snapshot);
                    break;
                }
                Err(fail) => return Err(fail),
            }
        }
        let mut blocks = Vec::from(self.parse_blocks(Env::DEFAULT)?);
        loop {
            let snapshot = self.snapshot();
            match self.parse_section() {
                Ok(section) => blocks.extend(section),
                Err(Fail::Empty) => {
                    self.restore(snapshot);
                    break;
                }
                Err(fail) => return Err(fail),
            }
        }
        self.eof()?;
        Ok(blocks)
    }

    // ----- directives -----

    fn directive_key(&mut self) -> PResult<String> {
        self.char_('#')?;
        let mut key = String::new();
        while let Some(ch) = self.peek().filter(|ch| is_letter(*ch) || *ch == '-') {
            key.push(ch);
            self.bump();
        }
        Ok(key)
    }

    fn directive(&mut self) -> PResult<()> {
        let mark = self.mark();
        let key = self.directive_key()?;
        let value = if self.amuse {
            self.amuse_directive_value()
        } else {
            self.emacs_directive_value()
        }
        .map_err(|fail| self.lift(mark, fail))?;
        let key = if key == "cover" {
            "cover-image".to_owned()
        } else {
            key
        };
        self.meta.push((key, value));
        Ok(())
    }

    fn emacs_directive_value(&mut self) -> PResult<Inlines> {
        self.space_char()?;
        let inlines = self.inlines_till(|p| p.inline_(Env::DEFAULT), |p| p.eol())?;
        Ok(builder::trim(inlines))
    }

    fn amuse_directive_value(&mut self) -> PResult<Inlines> {
        self.many1_spaces()?;
        let inlines = self.inlines1_till(
            |p| p.inline(Env::DEFAULT),
            |p| p.look_ahead(|p| p.end_of_directive()),
        )?;
        self.skip_blanklines();
        Ok(builder::trim(inlines))
    }

    fn end_of_directive(&mut self) -> PResult<()> {
        choice!(
            self,
            self.eof(),
            self.attempt(|p| {
                p.newline()?;
                choice!(p, p.blankline(), p.directive_key().map(|_| ()))
            })
        )
    }

    // ----- sections and block sequences -----

    fn parse_section(&mut self) -> PResult<Blocks> {
        choice!(
            self,
            {
                let mark = self.mark();
                self.emacs_heading(Env::DEFAULT).and_then(|heading| {
                    let rest = self
                        .parse_blocks(Env::DEFAULT)
                        .map_err(|fail| self.lift(mark, fail))?;
                    Ok(prepend(heading, rest))
                })
            },
            self.amuse_heading_until(Env::DEFAULT, &|p, env| p
                .parse_blocks(env)
                .map(Rest::Blocks))
                .and_then(|(heading, rest)| Ok(prepend(heading, rest.into_blocks()?))),
        )
    }

    /// Section content up to the end of input or the next heading.
    fn parse_blocks(&mut self, env: Env) -> PResult<Blocks> {
        self.enter()?;
        let result = self.attempt(|p| {
            choice!(
                p,
                p.eof().map(|()| Blocks::new()),
                p.look_ahead(|p| p.heading_start()).map(|_| Blocks::new()),
                p.parse_blocks_list_start(env),
                p.parse_blocks_block_start(env),
                p.parse_blocks_para_start(env),
            )
        });
        self.leave();
        result
    }

    fn parse_blocks_list_start(&mut self, env: Env) -> PResult<Blocks> {
        let end: End = &|p, env| p.parse_blocks(env).map(Rest::Blocks);
        let env = env.allow_para();
        let (blocks, rest) = choice!(
            self,
            self.any_list_until(env, end),
            self.amuse_note_block_until(env, end),
        )?;
        Ok(prepend(blocks, rest.into_blocks()?))
    }

    fn parse_blocks_block_start(&mut self, env: Env) -> PResult<Blocks> {
        let mark = self.mark();
        let blocks = choice!(self, self.block_elements(env), self.emacs_note_block(env))?;
        let rest = self
            .parse_blocks(env.allow_para())
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(prepend(blocks, rest))
    }

    fn parse_blocks_para_start(&mut self, env: Env) -> PResult<Blocks> {
        let mark = self.mark();
        let indent = self.skip_spaces();
        let end: End = &|p, env| p.parse_blocks(env).map(Rest::Blocks);
        let (para, rest) = self
            .para_until(env, end)
            .map_err(|fail| self.lift(mark, fail))?;
        let blocks = if (2..6).contains(&indent) {
            vec![Block::BlockQuote(para)]
        } else {
            para
        };
        Ok(prepend(blocks, rest.into_blocks()?))
    }

    /// Block content of an HTML-like element, up to `stop`.
    fn parse_blocks_till(&mut self, env: Env, stop: Stop) -> PResult<Blocks> {
        self.enter()?;
        let result = self.attempt(|p| {
            let tail: End = &|p, env| {
                choice!(
                    p,
                    stop(p, env).map(|()| Rest::Blocks(Blocks::new())),
                    p.parse_blocks_till(env, stop).map(Rest::Blocks),
                )
            };
            choice!(
                p,
                stop(p, env).map(|()| Blocks::new()),
                p.any_list_until(env.allow_para(), tail)
                    .and_then(|(blocks, rest)| Ok(prepend(blocks, rest.into_blocks()?))),
                {
                    let mark = p.mark();
                    p.block_elements(env).and_then(|blocks| {
                        let rest = p
                            .parse_blocks_till(env.allow_para(), stop)
                            .map_err(|fail| p.lift(mark, fail))?;
                        Ok(prepend(blocks, rest))
                    })
                },
                p.para_until(env, tail)
                    .and_then(|(blocks, rest)| Ok(prepend(blocks, rest.into_blocks()?))),
            )
        });
        self.leave();
        result
    }

    fn block_elements(&mut self, env: Env) -> PResult<Vec<Block>> {
        choice!(
            self,
            self.blankline().map(|()| Vec::new()),
            self.comment(),
            self.separator(),
            self.pagebreak(),
            self.example(),
            self.example_tag(),
            self.literal_tag(),
            self.html_content(env, "center").map(|(_, blocks)| blocks),
            self.html_content(env, "right").map(|(_, blocks)| blocks),
            self.html_content(env, "quote")
                .map(|(_, blocks)| vec![Block::BlockQuote(blocks)]),
            self.html_content(env, "div")
                .map(|(attr, blocks)| vec![Block::Div(attr, blocks)]),
            self.amuse_class_div(env, "biblio"),
            self.amuse_class_div(env, "play"),
            self.verse_tag(env),
            self.line_block(env),
            self.grid_table(env),
            self.table(env),
            self.comment_tag(),
        )
    }

    // ----- paragraphs and headings -----

    fn para_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        if env.in_para {
            return Err(Fail::Empty);
        }
        let (inlines, rest) = self.para_contents_until(env, end)?;
        Ok((vec![Block::Para(inlines)], rest))
    }

    fn para_contents_until(&mut self, env: Env, end: End) -> PResult<(Inlines, Rest)> {
        let mark = self.mark();
        let mut inlines = Vec::new();
        loop {
            self.tick()?;
            let ended = self.attempt(|p| {
                p.spaces_till_eol()?;
                end(
                    p,
                    Env {
                        in_para: true,
                        ..env
                    },
                )
            });
            match ended {
                Ok(rest) => return Ok((builder::trim(inlines), rest)),
                Err(Fail::Abort(abort)) => return Err(Fail::Abort(abort)),
                Err(_) => {}
            }
            match self.inline(env) {
                Ok(piece) => builder::append(&mut inlines, piece),
                Err(fail) => return Err(self.lift(mark, fail)),
            }
        }
    }

    fn anchor_name(&mut self) -> PResult<String> {
        self.attempt(|p| {
            p.first_column()?;
            p.char_('#')?;
            let first = p.satisfy(is_letter)?;
            let mut name = String::from(first);
            while let Some(ch) = p
                .peek()
                .filter(|ch| is_letter(*ch) || ch.is_ascii_digit() || *ch == '-')
            {
                name.push(ch);
                p.bump();
            }
            Ok(name)
        })
    }

    fn heading_start(&mut self) -> PResult<(String, i64)> {
        self.attempt(|p| {
            let anchor = choice!(
                p,
                p.attempt(|p| {
                    let name = p.anchor_name()?;
                    p.spaces_till_eol()?;
                    Ok(name)
                }),
                Ok(String::new()),
            )?;
            p.first_column()?;
            let mut level = 0;
            while p.peek() == Some('*') {
                p.bump();
                level += 1;
            }
            if level == 0 {
                return Err(Fail::Empty);
            }
            p.space_char()?;
            Ok((anchor, level))
        })
    }

    fn heading(&mut self, level: i64, anchor: &str, content: Inlines) -> Vec<Block> {
        let identifier = self.identifiers.register(anchor, &content);
        vec![Block::Header(
            level,
            Attr {
                identifier,
                ..Attr::empty()
            },
            content,
        )]
    }

    fn emacs_heading(&mut self, env: Env) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            if p.amuse {
                return Err(Fail::Empty);
            }
            let (anchor, level) = p.heading_start()?;
            let inlines = p.inlines_till(|p| p.inline(env), |p| p.eol())?;
            let content = builder::trim(inlines);
            Ok(p.heading(level, &anchor, content))
        })
    }

    fn amuse_heading_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        self.attempt(|p| {
            if !p.amuse {
                return Err(Fail::Empty);
            }
            let (anchor, level) = p.heading_start()?;
            let (content, rest) = p.para_contents_until(env, end)?;
            Ok((p.heading(level, &anchor, content), rest))
        })
    }

    // ----- simple block elements -----

    fn comment(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            p.first_column()?;
            p.char_(';')?;
            if p.space_char().is_ok() {
                while p.peek().is_some_and(|ch| ch != '\n') {
                    p.bump();
                }
            }
            p.eol()?;
            Ok(Vec::new())
        })
    }

    fn separator(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            p.string("----")?;
            while p.peek() == Some('-') {
                p.bump();
            }
            p.skip_spaces();
            p.eol()?;
            Ok(vec![Block::HorizontalRule])
        })
    }

    fn pagebreak(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            for _ in 0..6 {
                p.space_char()?;
            }
            p.skip_spaces();
            p.string("* * * * *")?;
            p.spaces_till_eol()?;
            Ok(vec![Block::Div(
                Attr {
                    key_values: vec![("style".into(), "page-break-before: always;".into())],
                    ..Attr::empty()
                },
                Vec::new(),
            )])
        })
    }

    fn example(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            p.string("{{{")?;
            if !p.closes_later("}}}") {
                return Err(Fail::Empty);
            }
            p.skip_spaces();
            let text = p.many_till_chars(|p| p.string("}}}"))?;
            Ok(vec![Block::CodeBlock(Attr::empty(), unindent(&text))])
        })
    }

    fn example_tag(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            p.skip_spaces();
            let attributes = p.open_tag("example")?;
            let text = p.many_till_chars(|p| p.close_tag("example"))?;
            p.spaces_till_eol()?;
            Ok(vec![Block::CodeBlock(
                html_attr(attributes),
                unindent(&text),
            )])
        })
    }

    fn literal_tag(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            p.skip_spaces();
            let attributes = p.open_tag("literal")?;
            p.spaces_till_eol()?;
            let text = p.many_till_chars(|p| p.close_tag("literal"))?;
            p.spaces_till_eol()?;
            Ok(vec![Block::RawBlock(
                literal_format(&attributes),
                unindent(&text),
            )])
        })
    }

    fn comment_tag(&mut self) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            p.skip_spaces();
            p.open_tag("comment")?;
            p.many_till(|p| p.any_char(), |p| p.close_tag("comment"))?;
            p.spaces_till_eol()?;
            Ok(Vec::new())
        })
    }

    /// Whether a mark that ends something occurs in the rest of the text.
    fn closes_later(&self, mark: &str) -> bool {
        self.source
            .closings
            .occurs_from(&self.source.chars, mark, self.pos)
    }

    fn html_content(&mut self, env: Env, tag: &'static str) -> PResult<(Attr, Vec<Block>)> {
        if !self.closes_later(&format!("</{tag}>")) {
            return Err(Fail::Empty);
        }
        self.attempt(|p| {
            let indent = p.get_indent();
            let attributes = p.open_tag(tag)?;
            p.spaces_till_eol()?;
            let stop: Stop = &|p, _| {
                p.attempt(|p| {
                    p.indent_with(indent)?;
                    p.close_tag(tag)
                })
            };
            let blocks = Vec::from(p.parse_blocks_till(env.allow_para(), stop)?);
            p.spaces_till_eol()?;
            Ok((html_attr(attributes), blocks))
        })
    }

    fn amuse_class_div(&mut self, env: Env, tag: &'static str) -> PResult<Vec<Block>> {
        if !self.amuse {
            return Err(Fail::Empty);
        }
        let (_, blocks) = self.html_content(env, tag)?;
        Ok(vec![Block::Div(
            Attr {
                classes: vec![tag.to_owned()],
                ..Attr::empty()
            },
            blocks,
        )])
    }

    fn verse_line(&mut self, env: Env) -> PResult<Inlines> {
        let mark = self.mark();
        let mut out = Vec::new();
        let mut spaces = String::new();
        while self.peek() == Some(' ') {
            self.bump();
            spaces.push('\u{a0}');
        }
        if !spaces.is_empty() {
            out.push(Inline::Str(spaces));
        }
        let inlines = self
            .inlines_till(|p| p.inline_(env), |p| p.eol())
            .map_err(|fail| self.lift(mark, fail))?;
        builder::append(&mut out, builder::trim(inlines));
        Ok(out)
    }

    fn verse_tag(&mut self, env: Env) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            let indent = p.get_indent();
            p.open_tag("verse")?;
            p.spaces_till_eol()?;
            let lines = p.many_till(
                |p| {
                    let mark = p.mark();
                    p.indent_with(indent)?;
                    p.verse_line(env).map_err(|fail| p.lift(mark, fail))
                },
                |p| {
                    p.attempt(|p| {
                        p.indent_with(indent)?;
                        p.close_tag("verse")
                    })
                },
            )?;
            p.spaces_till_eol()?;
            Ok(vec![Block::LineBlock(lines)])
        })
    }

    fn verse_marker_line(&mut self, env: Env) -> PResult<Inlines> {
        choice!(
            self,
            self.attempt(|p| {
                p.char_('>')?;
                p.blankline()?;
                Ok(Vec::new())
            }),
            self.attempt(|p| {
                p.try_string("> ")?;
                p.verse_line(env)
            }),
        )
    }

    fn line_block(&mut self, env: Env) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            let indent = p.get_indent();
            let mut lines = vec![p.verse_marker_line(env)?];
            loop {
                p.tick()?;
                match p.attempt(|p| {
                    p.attempt(|p| p.indent_with(indent))?;
                    p.verse_marker_line(env)
                }) {
                    Ok(line) => lines.push(line),
                    Err(Fail::Abort(abort)) => return Err(Fail::Abort(abort)),
                    Err(_) => break,
                }
            }
            Ok(vec![Block::LineBlock(lines)])
        })
    }

    // ----- tables -----

    fn grid_header(&mut self) -> PResult<Vec<usize>> {
        self.attempt(|p| {
            p.char_('+')?;
            let mut widths = Vec::new();
            loop {
                match p.attempt(|p| {
                    let mut width = 0;
                    while p.peek() == Some('-') {
                        p.bump();
                        width += 1;
                    }
                    if width == 0 {
                        return Err(Fail::Empty);
                    }
                    p.char_('+')?;
                    Ok(width)
                }) {
                    Ok(width) => widths.push(width),
                    Err(Fail::Abort(abort)) => return Err(Fail::Abort(abort)),
                    Err(_) => break,
                }
            }
            if widths.is_empty() {
                return Err(Fail::Empty);
            }
            p.spaces_till_eol()?;
            Ok(widths)
        })
    }

    fn grid_raw_line(&mut self, widths: &[usize]) -> PResult<Vec<String>> {
        self.char_('|')?;
        let mut cells = Vec::with_capacity(widths.len());
        for width in widths {
            let mut cell = String::new();
            for _ in 0..*width {
                cell.push(self.any_char()?);
            }
            self.char_('|')?;
            cells.push(cell);
        }
        self.spaces_till_eol()?;
        Ok(cells)
    }

    fn grid_row(&mut self, env: Env, indent: usize, widths: &[usize]) -> PResult<Vec<Vec<Block>>> {
        self.attempt(|p| {
            let mut lines = Vec::new();
            loop {
                p.tick()?;
                match p.attempt(|p| {
                    p.indent_with(indent)?;
                    p.grid_raw_line(widths)
                }) {
                    Ok(line) => lines.push(line),
                    Err(Fail::Abort(abort)) => return Err(Fail::Abort(abort)),
                    Err(_) => break,
                }
            }
            if lines.is_empty() {
                return Err(Fail::Empty);
            }
            p.indent_with(indent)?;
            p.grid_header()?;
            (0..widths.len())
                .map(|column| {
                    let text: String = lines
                        .iter()
                        .map(|line| format!("{}\n", trim_end_white(&line[column])))
                        .collect();
                    p.parse_from_string(env, &text)
                })
                .collect()
        })
    }

    /// `parseFromString'`: parse `text` as a separate chunk with the same
    /// reader state, then return to the main input.
    fn parse_from_string(&mut self, env: Env, text: &str) -> PResult<Vec<Block>> {
        let source = std::mem::replace(&mut self.source, Source::new(text, true));
        let pos = std::mem::replace(&mut self.pos, 0);
        let last_str = self.last_str.take();
        let result = self.parse_blocks(env);
        self.source = source;
        self.pos = pos;
        if result.is_ok() {
            self.last_str = last_str;
        }
        result.map(Vec::from)
    }

    fn grid_table(&mut self, env: Env) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            let indent = p.get_indent();
            let widths = p.grid_header()?;
            let mut rows = vec![p.grid_row(env, indent, &widths)?];
            loop {
                let snapshot = p.snapshot();
                match p.grid_row(env, indent, &widths) {
                    Ok(row) => rows.push(row),
                    Err(Fail::Empty) => {
                        p.restore(snapshot);
                        break;
                    }
                    Err(fail) => return Err(fail),
                }
            }
            Ok(vec![simple_table(Vec::new(), None, rows)])
        })
    }

    fn table_separator(&mut self, bars: usize) -> PResult<()> {
        self.attempt(|p| {
            p.many1_spaces()?;
            for _ in 0..bars {
                p.char_('|')?;
            }
            p.look_ahead(|p| choice!(p, p.many1_spaces(), p.newline()))
        })
    }

    fn table_cell(&mut self, env: Env, last: bool, bars: usize) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            let inlines = p.inlines_till(
                |p| p.inline_(env),
                |p| {
                    if last {
                        p.eol()
                    } else {
                        p.table_separator(bars)
                    }
                },
            )?;
            Ok(plain(builder::trim(inlines)))
        })
    }

    fn table_cells(&mut self, env: Env, bars: usize) -> PResult<Vec<Vec<Block>>> {
        let mark = self.mark();
        let first = self.table_cell(env, false, bars)?;
        let mut rest = choice!(
            self,
            self.table_cells(env, bars),
            self.table_cell(env, true, bars).map(|cell| vec![cell]),
        )
        .map_err(|fail| self.lift(mark, fail))?;
        rest.insert(0, first);
        Ok(rest)
    }

    fn table_caption(&mut self, env: Env) -> PResult<Inlines> {
        self.attempt(|p| {
            p.skip_spaces();
            p.string("|+")?;
            let inlines = p.inlines1_till(
                |p| p.inline(env),
                |p| {
                    p.attempt(|p| {
                        p.string("+|")?;
                        p.eol()
                    })
                },
            )?;
            Ok(builder::trim(inlines))
        })
    }

    /// Whether the rest of the current line contains white space followed
    /// by `bars` bars. The reference only reads a row whose first line has
    /// such a separator, even when a cell's markup continues on later lines
    /// (an emphasis spanning a line break cannot hide the first separator).
    fn line_has_separator(&self, bars: usize) -> bool {
        let chars = &self.source.chars[self.pos..];
        let line = &chars[..chars
            .iter()
            .position(|ch| *ch == '\n')
            .unwrap_or(chars.len())];
        (1..line.len()).any(|index| {
            is_space_char(line[index - 1])
                && line.len() >= index + bars
                && line[index..index + bars].iter().all(|ch| *ch == '|')
        })
    }

    fn table_row(&mut self, env: Env, bars: usize) -> PResult<Vec<Vec<Block>>> {
        if !self.line_has_separator(bars) {
            return Err(Fail::Empty);
        }
        self.attempt(|p| p.table_cells(env, bars))
    }

    fn table_element(&mut self, env: Env) -> PResult<TableElement> {
        choice!(
            self,
            self.table_row(env, 2).map(TableElement::Header),
            self.table_row(env, 1).map(TableElement::Body),
            self.table_row(env, 3).map(TableElement::Footer),
            self.table_caption(env).map(TableElement::Caption),
        )
    }

    fn table(&mut self, env: Env) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            let mut elements = vec![p.table_element(env)?];
            loop {
                p.tick()?;
                let snapshot = p.snapshot();
                match p.table_element(env) {
                    Ok(element) => elements.push(element),
                    Err(Fail::Empty) => {
                        p.restore(snapshot);
                        break;
                    }
                    Err(fail) => return Err(fail),
                }
            }
            let mut caption = None;
            let (mut headers, mut body, mut footers) = (Vec::new(), Vec::new(), Vec::new());
            for element in elements {
                match element {
                    TableElement::Header(row) => headers.push(row),
                    TableElement::Body(row) => body.push(row),
                    TableElement::Footer(row) => footers.push(row),
                    TableElement::Caption(inlines) => {
                        caption.get_or_insert(inlines);
                    }
                }
            }
            let mut headers = headers.into_iter();
            let head = headers.next();
            let rows = headers.chain(body).chain(footers).collect();
            Ok(vec![simple_table(
                plain(caption.unwrap_or_default()),
                head,
                rows,
            )])
        })
    }

    // ----- lists and notes -----

    fn any_list_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        choice!(
            self,
            self.bullet_list_until(env, end),
            self.ordered_list_until(env, end),
            self.definition_list_until(env, end),
        )
    }

    /// One list item's blocks; `pre` parses the following item and `end`
    /// whatever follows the list.
    fn list_item_contents_until(
        &mut self,
        env: Env,
        column: usize,
        pre: End,
        end: End,
    ) -> PResult<(Blocks, Rest)> {
        self.enter()?;
        let result = self.list_item_contents(env, column, pre, end);
        self.leave();
        result
    }

    fn list_item_contents(
        &mut self,
        env: Env,
        column: usize,
        pre: End,
        end: End,
    ) -> PResult<(Blocks, Rest)> {
        let tail: End = &|p, env| {
            choice!(
                p,
                pre(p, env).map(|rest| Rest::Pair(Blocks::new(), Box::new(rest))),
                p.attempt(|p| {
                    let blank = p.blankline().is_ok();
                    p.skip_blanklines();
                    p.indent_with(column)?;
                    let env = Env {
                        in_para: env.in_para && !blank,
                        ..env
                    };
                    let (blocks, rest) = p.list_item_contents_until(env, column, pre, end)?;
                    Ok(Rest::Pair(blocks, Box::new(rest)))
                }),
                end(p, env).map(|rest| Rest::Pair(Blocks::new(), Box::new(rest))),
            )
        };
        let joined = |(blocks, pair): (Vec<Block>, Rest)| -> PResult<(Blocks, Rest)> {
            let (more, rest) = pair.into_pair()?;
            Ok((prepend(blocks, more), rest))
        };
        choice!(
            self,
            self.attempt(|p| p.any_list_until(env.allow_para(), tail).and_then(joined)),
            self.attempt(|p| {
                let blocks = p.block_elements(env)?;
                let pair = tail(p, env.allow_para())?;
                joined((blocks, pair))
            }),
            self.attempt(|p| p.para_until(env, tail).and_then(joined)),
        )
    }

    fn list_marker_or_eol(&mut self) -> PResult<()> {
        choice!(self, self.space_char(), self.look_ahead(|p| p.eol()))
    }

    fn bullet_list_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        self.attempt(|p| {
            let indent = p.get_indent();
            if indent == 0 {
                return Err(Fail::Empty);
            }
            let (items, rest) = p.bullet_list_items_until(env, indent, end)?;
            Ok((vec![Block::BulletList(Vec::from(items))], rest))
        })
    }

    fn bullet_list_items_until(
        &mut self,
        env: Env,
        indent: usize,
        end: End,
    ) -> PResult<(Items, Rest)> {
        self.attempt(|p| {
            p.char_('-')?;
            p.list_marker_or_eol()?;
            let pre: End = &|p, env| {
                p.attempt(|p| {
                    let _ = p.blankline();
                    p.indent_with(indent)?;
                    let (items, rest) = p.bullet_list_items_until(env, indent, end)?;
                    Ok(Rest::Items(items, Box::new(rest)))
                })
            };
            let after: End =
                &|p, env| end(p, env).map(|rest| Rest::Items(Items::new(), Box::new(rest)));
            let (item, rest) =
                p.list_item_contents_until(env.allow_para(), indent + 2, pre, after)?;
            let (mut items, rest) = rest.into_items()?;
            items.push_front(Vec::from(item));
            Ok((items, rest))
        })
    }

    fn ordered_list_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        self.attempt(|p| {
            let indent = p.get_indent();
            if indent == 0 {
                return Err(Fail::Empty);
            }
            let (style, start) = p.any_ordered_marker()?;
            let (items, rest) = p.ordered_list_items_until(env, indent, style, end)?;
            Ok((
                vec![Block::OrderedList(
                    ListAttributes {
                        start,
                        style,
                        delimiter: ListNumberDelimiter::Period,
                    },
                    Vec::from(items),
                )],
                rest,
            ))
        })
    }

    fn any_ordered_marker(&mut self) -> PResult<(ListNumberStyle, i64)> {
        let mark = self.mark();
        let marker = choice!(
            self,
            self.decimal(),
            self.roman(false),
            self.roman(true),
            self.alpha(false),
            self.alpha(true),
        )?;
        self.char_('.').map_err(|fail| self.lift(mark, fail))?;
        Ok(marker)
    }

    fn ordered_marker(&mut self, style: ListNumberStyle) -> PResult<()> {
        let mark = self.mark();
        match style {
            ListNumberStyle::LowerRoman => self.roman(false),
            ListNumberStyle::UpperRoman => self.roman(true),
            ListNumberStyle::LowerAlpha => self.alpha(false),
            ListNumberStyle::UpperAlpha => self.alpha(true),
            _ => self.decimal(),
        }?;
        self.char_('.').map_err(|fail| self.lift(mark, fail))
    }

    fn decimal(&mut self) -> PResult<(ListNumberStyle, i64)> {
        let mut value: i64 = 0;
        let mut digits = 0;
        while let Some(digit) = self.peek().and_then(|ch| ch.to_digit(10)) {
            self.bump();
            value = value.wrapping_mul(10).wrapping_add(i64::from(digit));
            digits += 1;
        }
        if digits == 0 {
            return Err(Fail::Empty);
        }
        Ok((ListNumberStyle::Decimal, value))
    }

    fn alpha(&mut self, upper: bool) -> PResult<(ListNumberStyle, i64)> {
        let ch = self.satisfy(|ch| {
            if upper {
                ch.is_ascii_uppercase()
            } else {
                ch.is_ascii_lowercase()
            }
        })?;
        let base = if upper { b'A' } else { b'a' };
        let style = if upper {
            ListNumberStyle::UpperAlpha
        } else {
            ListNumberStyle::LowerAlpha
        };
        Ok((style, i64::from(ch as u8 - base) + 1))
    }

    /// Pandoc's `romanNumeral`.
    fn roman(&mut self, upper: bool) -> PResult<(ListNumberStyle, i64)> {
        let letter = |ch: char| if upper { ch } else { ch.to_ascii_lowercase() };
        let style = if upper {
            ListNumberStyle::UpperRoman
        } else {
            ListNumberStyle::LowerRoman
        };
        if !self
            .peek()
            .is_some_and(|ch| "IVXLCDM".chars().any(|numeral| letter(numeral) == ch))
        {
            return Err(Fail::Empty);
        }
        // (numerals, value, repeatable) in the reference's order: runs of
        // one numeral or a single subtractive pair.
        const STEPS: &[(&str, i64, bool)] = &[
            ("M", 1000, true),
            ("CM", 900, false),
            ("D", 500, false),
            ("CD", 400, false),
            ("C", 100, true),
            ("XC", 90, false),
            ("L", 50, false),
            ("XL", 40, false),
            ("X", 10, true),
            ("IX", 9, false),
            ("V", 5, false),
            ("IV", 4, false),
            ("I", 1, true),
        ];
        let mut total = 0;
        for (numerals, value, repeatable) in STEPS {
            loop {
                let matches = numerals
                    .chars()
                    .enumerate()
                    .all(|(offset, numeral)| self.peek_at(offset) == Some(letter(numeral)));
                if !matches {
                    break;
                }
                for _ in numerals.chars() {
                    self.bump();
                }
                total += value;
                if !repeatable {
                    break;
                }
            }
        }
        Ok((style, total))
    }

    fn ordered_list_items_until(
        &mut self,
        env: Env,
        indent: usize,
        style: ListNumberStyle,
        end: End,
    ) -> PResult<(Items, Rest)> {
        self.attempt(|p| {
            let column = p.column();
            p.list_marker_or_eol()?;
            let pre: End = &|p, env| {
                p.attempt(|p| {
                    let _ = p.blankline();
                    p.indent_with(indent)?;
                    p.ordered_marker(style)?;
                    let (items, rest) = p.ordered_list_items_until(env, indent, style, end)?;
                    Ok(Rest::Items(items, Box::new(rest)))
                })
            };
            let after: End =
                &|p, env| end(p, env).map(|rest| Rest::Items(Items::new(), Box::new(rest)));
            let (item, rest) = p.list_item_contents_until(env.allow_para(), column, pre, after)?;
            let (mut items, rest) = rest.into_items()?;
            items.push_front(Vec::from(item));
            Ok((items, rest))
        })
    }

    fn definition_list_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        self.attempt(|p| {
            let indent = p.get_indent();
            if p.amuse && indent == 0 {
                return Err(Fail::Empty);
            }
            let (items, rest) = p.definition_items_until(env, indent, end)?;
            Ok((vec![Block::DefinitionList(Vec::from(items))], rest))
        })
    }

    fn definition_items_until(
        &mut self,
        env: Env,
        indent: usize,
        end: End,
    ) -> PResult<(VecDeque<DefinitionItem>, Rest)> {
        self.attempt(|p| {
            let column = p.column();
            let inlines = p.inlines_till(|p| p.inline_(env), |p| p.try_string("::"))?;
            let term = builder::trim(inlines);
            let after: End = &|p, env| {
                choice!(
                    p,
                    p.attempt(|p| {
                        let _ = p.blankline();
                        p.indent_with(indent)?;
                        let (items, rest) = p.definition_items_until(env, indent, end)?;
                        Ok(Rest::Definitions(items, Box::new(rest)))
                    }),
                    end(p, env).map(|rest| Rest::Definitions(VecDeque::new(), Box::new(rest))),
                )
            };
            let (definitions, rest) = p.descriptions_until(env, column, after)?;
            let (mut items, rest) = rest.into_definitions()?;
            items.push_front((term, Vec::from(definitions)));
            Ok((items, rest))
        })
    }

    fn descriptions_until(&mut self, env: Env, column: usize, end: End) -> PResult<(Items, Rest)> {
        let mark = self.mark();
        self.list_marker_or_eol()?;
        let pre: End = &|p, env| {
            p.attempt(|p| {
                let _ = p.blankline();
                p.indent_with(column)?;
                p.many_till(|p| p.space_char(), |p| p.string("::"))?;
                let (items, rest) = p.descriptions_until(env, column, end)?;
                Ok(Rest::Items(items, Box::new(rest)))
            })
        };
        let after: End =
            &|p, env| end(p, env).map(|rest| Rest::Items(Items::new(), Box::new(rest)));
        let (item, rest) = self
            .list_item_contents_until(env.allow_para(), column, pre, after)
            .map_err(|fail| self.lift(mark, fail))?;
        let (mut items, rest) = rest.into_items()?;
        items.push_front(Vec::from(item));
        Ok((items, rest))
    }

    fn note_marker(&mut self) -> PResult<String> {
        let marker = |p: &mut Self, open: char, close: char| {
            p.attempt(|p| {
                p.char_(open)?;
                let first = p.satisfy(|ch| ('1'..='9').contains(&ch))?;
                let digits =
                    p.many_till(|p| p.satisfy(|ch| ch.is_ascii_digit()), |p| p.char_(close))?;
                let mut text = String::from(open);
                text.push(first);
                text.extend(digits);
                text.push(close);
                Ok(text)
            })
        };
        choice!(self, marker(self, '[', ']'), marker(self, '{', '}'))
    }

    fn amuse_note_block_until(&mut self, env: Env, end: End) -> PResult<(Vec<Block>, Rest)> {
        self.attempt(|p| {
            if !p.amuse {
                return Err(Fail::Empty);
            }
            let marker = p.note_marker()?;
            let column = p.column();
            p.list_marker_or_eol()?;
            let never: End = &|_, _| Err(Fail::Empty);
            let (content, rest) =
                p.list_item_contents_until(env.allow_para(), column, never, end)?;
            p.notes.push((marker, Vec::from(content)));
            Ok((Vec::new(), rest))
        })
    }

    fn emacs_note_block(&mut self, env: Env) -> PResult<Vec<Block>> {
        self.attempt(|p| {
            if p.amuse {
                return Err(Fail::Empty);
            }
            let marker = p.note_marker()?;
            let blocks = p.many1_till(
                |p| p.emacs_block(env),
                |p| choice!(p, p.eof(), p.look_ahead(|p| p.note_marker()).map(|_| ())),
            )?;
            p.notes
                .push((marker, blocks.into_iter().flatten().collect()));
            Ok(Vec::new())
        })
    }

    /// `parseBlock`: one block element or a paragraph that stops before one.
    fn emacs_block(&mut self, env: Env) -> PResult<Vec<Block>> {
        let end: End = &|p, env| {
            p.attempt(|p| {
                choice!(
                    p,
                    p.eof(),
                    p.look_ahead(|p| p.block_elements(env)).map(|_| ()),
                )
            })
            .map(|()| Rest::Blocks(Blocks::new()))
        };
        choice!(
            self,
            self.block_elements(env),
            self.para_until(env, end).map(|(blocks, _)| blocks),
        )
    }

    // ----- inlines -----

    /// `inline`: a soft break or any other inline.
    fn inline(&mut self, env: Env) -> PResult<Inlines> {
        self.enter()?;
        let result = choice!(self, self.endline(), self.inline_(env));
        self.leave();
        result
    }

    fn endline(&mut self) -> PResult<Inlines> {
        self.attempt(|p| {
            p.newline()?;
            p.not_followed_by(|p| p.blankline())?;
            p.last_space = Some(p.position_key());
            Ok(vec![Inline::SoftBreak])
        })
    }

    /// `inline'`: any inline except a soft break. Alternatives are filtered
    /// by their first character; each would fail without consuming anyway.
    fn inline_(&mut self, env: Env) -> PResult<Inlines> {
        self.tick()?;
        let Some(c) = self.peek() else {
            return Err(Fail::Empty);
        };
        let tag = c == '<';
        choice!(
            self,
            if is_space_char(c) {
                self.whitespace()
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.try_string("<br>").map(|()| vec![Inline::LineBreak])
            } else {
                Err(Fail::Empty)
            },
            if c == '#' {
                self.anchor()
            } else {
                Err(Fail::Empty)
            },
            if c == '[' || c == '{' {
                self.footnote(env)
            } else {
                Err(Fail::Empty)
            },
            if c == '*' {
                self.emphasis(env, "***", '*')
                    .map(|content| vec![Inline::Strong(vec![Inline::Emph(content)])])
            } else {
                Err(Fail::Empty)
            },
            if c == '*' {
                self.emphasis(env, "**", '*')
                    .map(|content| vec![Inline::Strong(content)])
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.inline_tag(env, "strong")
                    .map(|content| vec![Inline::Strong(content)])
            } else {
                Err(Fail::Empty)
            },
            if c == '*' {
                self.emphasis(env, "*", '*')
                    .map(|content| vec![Inline::Emph(content)])
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.inline_tag(env, "em")
                    .map(|content| vec![Inline::Emph(content)])
            } else {
                Err(Fail::Empty)
            },
            if c == '_' && !self.amuse {
                self.emphasis(env, "_", '\0')
                    .map(|content| vec![Inline::Underline(content)])
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.inline_tag(env, "sup")
                    .map(|content| vec![Inline::Superscript(content)])
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.inline_tag(env, "sub")
                    .map(|content| vec![Inline::Subscript(content)])
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.inline_tag(env, "del")
                    .map(|content| vec![Inline::Strikeout(content)])
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.verbatim_tag()
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.class_tag(env)
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.direction_span(env, "<<<", ">>>", "rtl")
            } else {
                Err(Fail::Empty)
            },
            if c == '>' {
                self.direction_span(env, ">>>", "<<<", "ltr")
            } else {
                Err(Fail::Empty)
            },
            if c == '~' {
                self.try_string("~~")
                    .map(|()| vec![Inline::Str("\u{a0}".into())])
            } else {
                Err(Fail::Empty)
            },
            if c == '[' {
                self.link_or_image(env)
            } else {
                Err(Fail::Empty)
            },
            if c == '=' {
                self.code()
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.code_tag()
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.math_tag()
            } else {
                Err(Fail::Empty)
            },
            if tag {
                self.inline_literal_tag()
            } else {
                Err(Fail::Empty)
            },
            if is_alpha_num(c) {
                self.str_()
            } else {
                Err(Fail::Empty)
            },
            if c == '*' {
                self.asterisks()
            } else {
                Err(Fail::Empty)
            },
            if !matches!(c, ' ' | '\t' | '\n' | '\r') {
                self.bump();
                Ok(vec![Inline::Str(c.to_string())])
            } else {
                Err(Fail::Empty)
            },
        )
    }

    fn whitespace(&mut self) -> PResult<Inlines> {
        self.many1_spaces()?;
        self.last_space = Some(self.position_key());
        Ok(vec![Inline::Space])
    }

    fn anchor(&mut self) -> PResult<Inlines> {
        self.attempt(|p| {
            let name = p.anchor_name()?;
            p.skip_spaces();
            Ok(vec![Inline::Span(
                Attr {
                    identifier: name,
                    ..Attr::empty()
                },
                Vec::new(),
            )])
        })
    }

    fn footnote(&mut self, env: Env) -> PResult<Inlines> {
        if env.in_link {
            return Err(Fail::Empty);
        }
        let marker = self.note_marker()?;
        Ok(vec![note_ref(marker)])
    }

    /// `emphasisBetween`: `open` must not touch a following `*` (when
    /// `star` is `*`), must not follow an alphanumeric word or precede white
    /// space; the closing marker must not follow white space or precede an
    /// alphanumeric character.
    fn emphasis(&mut self, env: Env, marker: &str, star: char) -> PResult<Inlines> {
        let delimiter = |p: &mut Self| -> PResult<()> {
            p.string(marker)?;
            if star == '*' {
                p.not_followed_by(|p| p.char_('*'))?;
            }
            Ok(())
        };
        self.attempt(|p| {
            p.at_start()?;
            delimiter(p)?;
            p.not_followed_by(|p| p.satisfy(haskell_is_space))?;
            let inlines = p.inlines1_till(
                |p| p.inline(env),
                |p| {
                    p.attempt(|p| {
                        p.no_space_before()?;
                        delimiter(p)?;
                        p.not_followed_by(|p| p.satisfy(is_alpha_num))
                    })
                },
            )?;
            Ok(builder::trim(inlines))
        })
    }

    fn open_tag(&mut self, tag: &str) -> PResult<Vec<(String, String)>> {
        self.attempt(|p| {
            p.char_('<')?;
            p.string(tag)?;
            p.many_till(
                |p| {
                    p.attempt(|p| {
                        p.many1_spaces()?;
                        let mut name = String::new();
                        while let Some(ch) = p.peek().filter(|ch| *ch != '=' && *ch != '\n') {
                            name.push(ch);
                            p.bump();
                        }
                        if name.is_empty() {
                            return Err(Fail::Empty);
                        }
                        p.string("=\"")?;
                        let value: String = p
                            .many_till(|p| p.satisfy(|ch| ch != '"'), |p| p.char_('"'))?
                            .into_iter()
                            .collect();
                        Ok((name, value))
                    })
                },
                |p| p.char_('>'),
            )
        })
    }

    fn close_tag(&mut self, tag: &str) -> PResult<()> {
        self.attempt(|p| {
            p.string("</")?;
            p.string(tag)?;
            p.char_('>')
        })
    }

    fn inline_tag(&mut self, env: Env, tag: &str) -> PResult<Inlines> {
        if !self.closes_later(&format!("</{tag}>")) {
            return Err(Fail::Empty);
        }
        self.attempt(|p| {
            p.open_tag(tag)?;
            let inlines = p.inlines_till(|p| p.inline(env), |p| p.close_tag(tag))?;
            Ok(inlines)
        })
    }

    fn verbatim_tag(&mut self) -> PResult<Inlines> {
        let mark = self.mark();
        self.open_tag("verbatim")?;
        let text = self
            .many_till_chars(|p| p.close_tag("verbatim"))
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(builder::text(&text))
    }

    fn class_tag(&mut self, env: Env) -> PResult<Inlines> {
        let mark = self.mark();
        let attributes = self.open_tag("class")?;
        let classes = attributes
            .iter()
            .find(|(name, _)| name == "name")
            .map(|(_, value)| words(value))
            .unwrap_or_default();
        let inlines = self
            .inlines_till(|p| p.inline(env), |p| p.close_tag("class"))
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(vec![Inline::Span(
            Attr {
                classes,
                ..Attr::empty()
            },
            inlines,
        )])
    }

    fn direction_span(
        &mut self,
        env: Env,
        open: &str,
        close: &str,
        direction: &str,
    ) -> PResult<Inlines> {
        if !self.closes_later(close) {
            return Err(Fail::Empty);
        }
        self.attempt(|p| {
            p.string(open)?;
            let inlines = p.inlines_till(|p| p.inline(env), |p| p.string(close))?;
            Ok(vec![Inline::Span(
                Attr {
                    key_values: vec![("dir".into(), direction.into())],
                    ..Attr::empty()
                },
                inlines,
            )])
        })
    }

    fn code(&mut self) -> PResult<Inlines> {
        self.attempt(|p| {
            p.at_start()?;
            p.char_('=')?;
            p.not_followed_by(|p| p.satisfy(|ch| is_space_char(ch) || ch == '\n'))?;
            let text = &p.source.chars;
            let closes = |at: usize| {
                text[at] == '=' && at > 0 && !matches!(text[at - 1], ' ' | '\t' | '\n' | '\r' | '=')
            };
            let places = &p.source.places;
            if places.next_where(text.len(), "=", p.pos, closes).is_none() {
                return Err(Fail::Empty);
            }
            let (body, last) = p.many_until(
                |p| {
                    choice!(
                        p,
                        p.satisfy(|ch| ch != '\n' && ch != '\r'),
                        p.attempt(|p| {
                            p.newline()?;
                            p.not_followed_by(|p| p.newline())?;
                            Ok('\n')
                        }),
                    )
                },
                |p| {
                    p.attempt(|p| {
                        let ch = p.satisfy(|ch| !matches!(ch, ' ' | '\t' | '\n' | '\r' | '='))?;
                        p.char_('=')?;
                        Ok(ch)
                    })
                },
            )?;
            p.not_followed_by(|p| p.satisfy(is_alpha_num))?;
            let mut text: String = body.into_iter().collect();
            text.push(last);
            Ok(vec![Inline::Code(Attr::empty(), text)])
        })
    }

    fn code_tag(&mut self) -> PResult<Inlines> {
        let mark = self.mark();
        let attributes = self.open_tag("code")?;
        let text = self
            .many_till_chars(|p| p.close_tag("code"))
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(vec![Inline::Code(html_attr(attributes), text)])
    }

    fn math_tag(&mut self) -> PResult<Inlines> {
        let mark = self.mark();
        self.open_tag("math")?;
        let text = self
            .many_till_chars(|p| p.close_tag("math"))
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(vec![Inline::Math(MathType::InlineMath, text)])
    }

    fn inline_literal_tag(&mut self) -> PResult<Inlines> {
        self.attempt(|p| {
            let attributes = p.open_tag("literal")?;
            let text = p.many_till_chars(|p| p.close_tag("literal"))?;
            Ok(vec![Inline::RawInline(literal_format(&attributes), text)])
        })
    }

    fn str_(&mut self) -> PResult<Inlines> {
        let mut text = String::new();
        while let Some(ch) = self.peek().filter(|ch| is_alpha_num(*ch)) {
            text.push(ch);
            self.bump();
        }
        if text.is_empty() {
            return Err(Fail::Empty);
        }
        self.last_str = Some(self.position_key());
        Ok(vec![Inline::Str(text)])
    }

    fn asterisks(&mut self) -> PResult<Inlines> {
        let mut text = String::new();
        while self.peek() == Some('*') {
            text.push('*');
            self.bump();
        }
        if text.is_empty() {
            return Err(Fail::Empty);
        }
        Ok(vec![Inline::Str(text)])
    }

    fn link_or_image(&mut self, env: Env) -> PResult<Inlines> {
        if !self.closes_later("]]") {
            return Err(Fail::Empty);
        }
        self.attempt(|p| choice!(p, p.link(env, "URL:"), p.image(env), p.link(env, "")))
    }

    fn link_content(&mut self, env: Env) -> PResult<Inlines> {
        let mark = self.mark();
        self.char_('[')?;
        let inlines = self
            .inlines_till(|p| p.inline(env), |p| p.char_(']'))
            .map_err(|fail| self.lift(mark, fail))?;
        Ok(builder::trim(inlines))
    }

    fn link(&mut self, env: Env, prefix: &str) -> PResult<Inlines> {
        self.attempt(|p| {
            if env.in_link {
                return Err(Fail::Empty);
            }
            p.string(&format!("[[{prefix}"))?;
            let url = p.many_till_chars(|p| p.char_(']'))?;
            let link_env = Env {
                in_link: true,
                ..env
            };
            let content = choice!(
                p,
                p.link_content(link_env),
                Ok(vec![Inline::Str(url.clone())])
            )?;
            p.char_(']')?;
            Ok(vec![Inline::Link(
                Attr::empty(),
                content,
                Target {
                    url,
                    title: String::new(),
                },
            )])
        })
    }

    fn image(&mut self, env: Env) -> PResult<Inlines> {
        self.attempt(|p| {
            p.string("[[")?;
            let (url, (extension, width, align)) = p.many_until(
                |p| p.satisfy(|ch| ch != ']'),
                |p| {
                    let mark = p.mark();
                    let options = p.image_extension_and_options()?;
                    p.char_(']').map_err(|fail| p.lift(mark, fail))?;
                    Ok(options)
                },
            )?;
            let content = choice!(p, p.link_content(env), Ok(Vec::new()))?;
            p.char_(']')?;
            let mut key_values = Vec::new();
            let mut classes = Vec::new();
            match align {
                Some('f') => {
                    key_values.push((
                        "width".to_owned(),
                        format!("{}%", width.as_deref().unwrap_or("100")),
                    ));
                    key_values.push(("height".to_owned(), "75%".to_owned()));
                }
                _ => {
                    if let Some(width) = width {
                        key_values.push(("width".to_owned(), format!("{width}%")));
                    }
                }
            }
            match align {
                Some('r') => classes.push("align-right".to_owned()),
                Some('l') => classes.push("align-left".to_owned()),
                _ => {}
            }
            let mut url: String = url.into_iter().collect();
            url.push_str(extension);
            Ok(vec![Inline::Image(
                Attr {
                    identifier: String::new(),
                    classes,
                    key_values,
                },
                content,
                Target {
                    url,
                    title: String::new(),
                },
            )])
        })
    }

    #[allow(clippy::type_complexity)]
    fn image_extension_and_options(
        &mut self,
    ) -> PResult<(&'static str, Option<String>, Option<char>)> {
        let mut extension = None;
        for candidate in IMAGE_EXTENSIONS {
            if self.try_string(candidate).is_ok() {
                extension = Some(*candidate);
                break;
            }
        }
        let Some(extension) = extension else {
            return Err(Fail::Empty);
        };
        let mut width = None;
        let mut align = None;
        if self.many1_spaces().is_ok() {
            let mut digits = String::new();
            while let Some(ch) = self.peek().filter(char::is_ascii_digit) {
                digits.push(ch);
                self.bump();
            }
            if !digits.is_empty() {
                width = Some(digits);
            }
            self.skip_spaces();
            if let Some(ch) = self.peek().filter(|ch| matches!(ch, 'r' | 'l' | 'f')) {
                self.bump();
                align = Some(ch);
            }
        }
        Ok((extension, width, align))
    }
}

fn literal_format(attributes: &[(String, String)]) -> String {
    attributes
        .iter()
        .find(|(name, _)| name == "style")
        .map(|(_, value)| value.clone())
        .unwrap_or_else(|| "html".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unindent_matches_reference_examples() {
        assert_eq!(unindent("\n  code\n   x\n"), "code\n x");
        assert_eq!(unindent("\n  a\n \n  b\n"), "a\n\nb");
        assert_eq!(unindent("\n  \n    \n"), "\n");
        assert_eq!(unindent("a\n  b\n"), "a\n  b");
        assert_eq!(unindent(""), "");
    }
}
