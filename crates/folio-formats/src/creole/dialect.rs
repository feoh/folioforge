//! Creole block and inline rules.
//!
//! This is a backtracking recursive-descent port of the reference reader's
//! grammar. Failures distinguish "nothing consumed" from "failed after
//! consuming input": only the former lets an alternative be tried, so the
//! reference's hard errors (an unterminated inline `{{{`, a list item with no
//! content) surface at the same places. Results that do not depend on the
//! caller are memoised by position, which keeps look-ahead checks linear and
//! their recursion shallow.
use super::inlines;
use super::uri;
use crate::common::closing::MarkPlaces;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, Row, Table, TableBody, TableFoot, TableHead, Target,
};
use std::collections::HashMap;

/// Characters that end a plain text run so another inline rule can start.
const SPECIAL_CHARS: &str = "*/~{}\\|[]()<>\"'";

/// Deepest nesting of emphasis attempts and sublists before the reader gives
/// up instead of risking stack exhaustion.
const MAX_NESTING: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ParseError {
    pub(super) position: usize,
    pub(super) message: String,
}

#[derive(Clone, Debug)]
enum Fail {
    /// Failed without consuming input; the next alternative may be tried.
    Empty,
    /// Failed after consuming input; only an enclosing back-tracking point
    /// (`attempt`) turns this into `Empty`.
    Consumed(ParseError),
    /// Nesting limit exceeded; never recovered.
    TooDeep,
}

type Parsed<T> = Result<(T, usize), Fail>;

/// Convert a consumed failure into a recoverable one.
fn attempt<T>(result: Parsed<T>) -> Parsed<T> {
    match result {
        Err(Fail::Consumed(_)) => Err(Fail::Empty),
        other => other,
    }
}

/// A failure after `consumed` became true is a consumed failure.
fn after_consuming(fail: Fail, position: usize) -> Fail {
    match fail {
        Fail::Empty => Fail::Consumed(ParseError {
            position,
            message: "unexpected input".to_owned(),
        }),
        other => other,
    }
}

pub(super) enum Error {
    Syntax(ParseError),
    TooDeep,
}

#[derive(Clone)]
struct ListItem {
    marker: char,
    level: usize,
    result: Result<(Vec<Inline>, usize), Fail>,
}

pub(super) struct Parser<'a> {
    text: &'a [char],
    /// `whitespace_only_from[p]`: the rest of the input is spaces/newlines.
    whitespace_only_from: Vec<bool>,
    inline_memo: HashMap<usize, Parsed<Vec<Inline>>>,
    paragraph_end_memo: HashMap<usize, bool>,
    list_item_memo: HashMap<usize, Option<ListItem>>,
    marks: MarkPlaces,
    depth: usize,
}

impl<'a> Parser<'a> {
    pub(super) fn new(text: &'a [char]) -> Self {
        let mut whitespace_only_from = vec![true; text.len() + 1];
        for at in (0..text.len()).rev() {
            whitespace_only_from[at] =
                matches!(text[at], ' ' | '\t' | '\n') && whitespace_only_from[at + 1];
        }
        Self {
            text,
            whitespace_only_from,
            inline_memo: HashMap::new(),
            paragraph_end_memo: HashMap::new(),
            list_item_memo: HashMap::new(),
            marks: MarkPlaces::default(),
            depth: 0,
        }
    }

    pub(super) fn document(&mut self) -> Result<Vec<Block>, Error> {
        self.prime_line_lookahead().map_err(Self::error)?;
        let mut blocks = Vec::new();
        let mut at = 0;
        loop {
            match self.block(at) {
                Ok((parsed, next)) => {
                    blocks.extend(parsed);
                    at = next;
                }
                Err(Fail::Empty) => break,
                Err(fail) => return Err(Self::error(fail)),
            }
        }
        if !self.whitespace_only_from[at] {
            return Err(Error::Syntax(ParseError {
                position: at,
                message: "unexpected input".to_owned(),
            }));
        }
        Ok(blocks)
    }

    fn error(fail: Fail) -> Error {
        match fail {
            Fail::Consumed(error) => Error::Syntax(error),
            Fail::TooDeep => Error::TooDeep,
            Fail::Empty => Error::Syntax(ParseError {
                position: 0,
                message: "unexpected input".to_owned(),
            }),
        }
    }

    /// Evaluate every line-start look-ahead from the end of the input
    /// backwards, so each later answer is already memoised when an earlier
    /// line needs it.
    fn prime_line_lookahead(&mut self) -> Result<(), Fail> {
        for at in (0..self.text.len()).rev() {
            if self.text[at] == '\n' {
                if let Some(ListItem {
                    result: Err(Fail::TooDeep),
                    ..
                }) = self.list_item(at + 1)
                {
                    return Err(Fail::TooDeep);
                }
                self.paragraph_end_after_newline(at)?;
            }
        }
        Ok(())
    }

    fn at(&self, at: usize) -> Option<char> {
        self.text.get(at).copied()
    }

    fn starts_with(&self, at: usize, literal: &str) -> bool {
        for (position, expected) in (at..).zip(literal.chars()) {
            if self.at(position) != Some(expected) {
                return false;
            }
        }
        true
    }

    fn skip_spaces(&self, mut at: usize) -> usize {
        while matches!(self.at(at), Some(' ' | '\t')) {
            at += 1;
        }
        at
    }

    /// Spaces then a newline; returns the position after the newline.
    fn blankline(&self, at: usize) -> Option<usize> {
        let after = self.skip_spaces(at);
        (self.at(after) == Some('\n')).then_some(after + 1)
    }

    fn enter(&mut self) -> Result<(), Fail> {
        if self.depth >= MAX_NESTING {
            return Err(Fail::TooDeep);
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    // ----- blocks -------------------------------------------------------

    fn block(&mut self, at: usize) -> Parsed<Vec<Block>> {
        let (blocks, end) = self.block_body(at)?;
        let mut end = end;
        while let Some(next) = self.blankline(end) {
            end = next;
        }
        Ok((blocks, end))
    }

    fn block_body(&mut self, at: usize) -> Parsed<Vec<Block>> {
        if let Some(mut end) = self.blankline(at) {
            while let Some(next) = self.blankline(end) {
                end = next;
            }
            return Ok((Vec::new(), end));
        }
        if let Some((block, end)) = self.nowiki(at) {
            return Ok((vec![block], end));
        }
        if let Some((block, end)) = self.header(at) {
            return Ok((vec![block], end));
        }
        if let Some(end) = self.horizontal_rule(at) {
            return Ok((vec![Block::HorizontalRule], end));
        }
        match self.any_list(1, at) {
            Err(Fail::Empty) => {}
            other => return other.map(|(block, end)| (vec![block], end)),
        }
        match attempt(self.table(at)) {
            Err(Fail::Empty) => {}
            other => return other.map(|(block, end)| (vec![block], end)),
        }
        self.para(at)
    }

    /// `{{{` on its own line through a line that is exactly `}}}`.
    fn nowiki(&self, at: usize) -> Option<(Block, usize)> {
        if !self.starts_with(at, "{{{") {
            return None;
        }
        let start = self.skip_spaces(at + 3);
        if self.at(start) != Some('\n') {
            return None;
        }
        let mut position = start + 1;
        let mut code = String::new();
        loop {
            if let Some(end) = self.nowiki_end(position) {
                return Some((Block::CodeBlock(Attr::empty(), code), end));
            }
            let (piece, next) = self
                .nowiki_closing_brackets(position)
                .or_else(|| self.nowiki_line(position))?;
            code.push_str(&piece);
            position = next;
        }
    }

    /// A newline (not followed by another), `}}}`, optional spaces, newline.
    fn nowiki_end(&self, at: usize) -> Option<usize> {
        if self.at(at) != Some('\n') || self.at(at + 1) == Some('\n') {
            return None;
        }
        if !self.starts_with(at + 1, "}}}") {
            return None;
        }
        let after = self.skip_spaces(at + 4);
        (self.at(after) == Some('\n')).then_some(after + 1)
    }

    /// An indented `}}}` line inside nowiki loses one leading space.
    fn nowiki_closing_brackets(&self, at: usize) -> Option<(String, usize)> {
        let mut piece = String::new();
        let mut position = at;
        if self.at(position) == Some('\n') {
            piece.push('\n');
            position += 1;
        }
        if self.at(position) != Some(' ') {
            return None;
        }
        position += 1;
        while self.at(position) == Some(' ') {
            piece.push(' ');
            position += 1;
        }
        if !self.starts_with(position, "}}}") {
            return None;
        }
        piece.push_str("}}}");
        position += 3;
        (self.at(position) == Some('\n')).then_some((piece, position))
    }

    fn nowiki_line(&self, at: usize) -> Option<(String, usize)> {
        let mut piece = String::new();
        let mut position = at;
        if self.at(position) == Some('\n') {
            piece.push('\n');
            position += 1;
        }
        loop {
            if self.at(position) == Some('\n') {
                return Some((piece, position));
            }
            piece.push(self.at(position)?);
            position += 1;
        }
    }

    fn header(&self, at: usize) -> Option<(Block, usize)> {
        let mut position = self.skip_spaces(at);
        let marks = position;
        while self.at(position) == Some('=') {
            position += 1;
        }
        let level = position - marks;
        if level == 0 || level > 6 {
            return None;
        }
        position = self.skip_spaces(position);
        let content_start = position;
        loop {
            if let Some(end) = self.header_end(position) {
                let content: String = self.text[content_start..position].iter().collect();
                return Some((
                    Block::Header(level as i64, Attr::empty(), vec![Inline::Str(content)]),
                    end,
                ));
            }
            match self.at(position) {
                Some('\n') | None => return None,
                Some(_) => position += 1,
            }
        }
    }

    fn header_end(&self, at: usize) -> Option<usize> {
        let mut position = self.skip_spaces(at);
        while self.at(position) == Some('=') {
            position += 1;
        }
        position = self.skip_spaces(position);
        (self.at(position) == Some('\n')).then_some(position + 1)
    }

    fn horizontal_rule(&self, at: usize) -> Option<usize> {
        let position = self.skip_spaces(at);
        if !self.starts_with(position, "----") {
            return None;
        }
        let position = self.skip_spaces(position + 4);
        (self.at(position) == Some('\n')).then_some(position + 1)
    }

    fn any_list(&mut self, level: usize, at: usize) -> Parsed<Block> {
        match self.list('*', level, at) {
            Err(Fail::Empty) => self.list('#', level, at),
            other => other,
        }
    }

    fn list(&mut self, marker: char, level: usize, at: usize) -> Parsed<Block> {
        let mut items: Vec<Vec<Block>> = Vec::new();
        let mut position = at;
        loop {
            match self.list_entry(marker, level, position) {
                Ok((item, next)) => {
                    items.push(item);
                    position = next;
                }
                Err(Fail::Empty) => break,
                Err(fail) => return Err(fail),
            }
        }
        if items.is_empty() {
            return Err(Fail::Empty);
        }
        let block = if marker == '*' {
            Block::BulletList(items)
        } else {
            Block::OrderedList(
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                items,
            )
        };
        Ok((block, position))
    }

    /// An item followed by its sublist, or else the item alone.
    fn list_entry(&mut self, marker: char, level: usize, at: usize) -> Parsed<Vec<Block>> {
        let with_sublist = attempt(self.list_item_at_level(marker, level, at).and_then(
            |(item, end)| {
                self.enter()?;
                let sublist = self.any_list(level + 1, end);
                self.leave();
                let (sublist, end) = sublist.map_err(|fail| after_consuming(fail, end))?;
                let mut blocks = plain(item);
                blocks.push(sublist);
                Ok((blocks, end))
            },
        ));
        match with_sublist {
            Err(Fail::Empty) => self
                .list_item_at_level(marker, level, at)
                .map(|(item, end)| (plain(item), end)),
            other => other,
        }
    }

    fn list_item_at_level(&mut self, marker: char, level: usize, at: usize) -> Parsed<Vec<Inline>> {
        match self.list_item(at) {
            Some(item) if item.marker == marker && item.level == level => item.result,
            _ => Err(Fail::Empty),
        }
    }

    fn any_list_item_ok(&mut self, level: usize, at: usize) -> bool {
        matches!(self.list_item(at), Some(item) if item.level == level && item.result.is_ok())
    }

    /// The list item whose marker run starts after optional spaces, at most
    /// one newline, and more spaces. Its marker and level are fixed by the
    /// source, so the parse is memoised by position.
    fn list_item(&mut self, at: usize) -> Option<ListItem> {
        if let Some(item) = self.list_item_memo.get(&at) {
            return item.clone();
        }
        let item = self.parse_list_item(at);
        self.list_item_memo.insert(at, item.clone());
        item
    }

    fn parse_list_item(&mut self, at: usize) -> Option<ListItem> {
        let mut position = self.skip_spaces(at);
        if self.at(position) == Some('\n') {
            position = self.skip_spaces(position + 1);
        }
        let marker = self.at(position).filter(|c| matches!(c, '*' | '#'))?;
        let run_start = position;
        while self.at(position) == Some(marker) {
            position += 1;
        }
        let level = position - run_start;
        // The marker run must be followed by some other character.
        self.at(position)?;
        let content_start = self.skip_spaces(position);
        let result = self
            .many1_till_inline(content_start, |parser, at| parser.item_end(level, at))
            .map(|(inlines, end)| (inlines::trim(inlines), end))
            .map_err(|fail| match fail {
                Fail::Empty => Fail::Consumed(ParseError {
                    position: content_start,
                    message: "unexpected ()".to_owned(),
                }),
                other => other,
            });
        Some(ListItem {
            marker,
            level,
            result,
        })
    }

    fn item_end(&mut self, level: usize, at: usize) -> Result<bool, Fail> {
        if self.paragraph_end(at)? {
            return Ok(true);
        }
        let mut levels = vec![level, level + 1];
        if level >= 3 {
            levels.push(level - 1);
        }
        for candidate in levels {
            if let Some(next_line) = self.blankline(at)
                && self.any_list_item_ok(candidate, next_line)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn table(&mut self, at: usize) -> Parsed<Block> {
        let (header, mut position) = match attempt(self.table_row(at, true)) {
            Ok((cells, end)) => (Some(cells), end),
            Err(Fail::Empty) => (None, at),
            Err(fail) => return Err(fail),
        };
        let mut rows = Vec::new();
        loop {
            match attempt(self.table_row(position, false)) {
                Ok((cells, end)) => {
                    rows.push(cells);
                    position = end;
                }
                Err(Fail::Empty) => break,
                Err(fail) => return Err(fail),
            }
        }
        if rows.is_empty() {
            return Err(Fail::Empty);
        }
        let header = header.unwrap_or_else(|| vec![Vec::new()]);
        let columns = rows
            .iter()
            .map(Vec::len)
            .chain([header.len()])
            .max()
            .unwrap_or(0);
        let row = |cells: Vec<Vec<Block>>| {
            let mut cells: Vec<Cell> = cells.into_iter().map(cell).collect();
            let filled = crate::table_fill::row_width(cells.len(), columns);
            cells.resize_with(filled, || cell(Vec::new()));
            Row {
                attr: Attr::empty(),
                cells,
            }
        };
        let table = Table {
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
                columns
            ],
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![row(header)],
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
        };
        Ok((Block::Table(Box::new(table)), position))
    }

    /// The first data row of a table, which is enough to tell that it is one.
    fn table_start(&mut self, at: usize) -> Parsed<Vec<Vec<Block>>> {
        let position = match attempt(self.table_row(at, true)) {
            Ok((_, end)) => end,
            Err(Fail::Empty) => at,
            Err(fail) => return Err(fail),
        };
        self.table_row(position, false)
    }

    /// One table row of `|=` header cells or `|` data cells.
    fn table_row(&mut self, at: usize, header: bool) -> Parsed<Vec<Vec<Block>>> {
        let mut position = self.skip_spaces(at);
        if self.row_end(position).is_some() {
            return Err(Fail::Empty);
        }
        let mut cells = Vec::new();
        loop {
            let opener = if header { "|=" } else { "|" };
            if !self.starts_with(position, opener) {
                return Err(Fail::Empty);
            }
            let content = position + opener.chars().count();
            // Data cells may be empty; header cells need content.
            let (inlines, end) = if !header && self.cell_end(content) {
                (Vec::new(), content)
            } else {
                self.many1_till_inline(content, |parser, at| Ok(parser.cell_end(at)))
                    .map_err(|fail| after_consuming(fail, content))?
            };
            cells.push(plain(inlines::trim(inlines)));
            position = end;
            if let Some(end) = self.row_end(position) {
                return Ok((cells, end));
            }
        }
    }

    fn row_end(&self, at: usize) -> Option<usize> {
        let mut position = at;
        if self.at(position) == Some('|') {
            position += 1;
        }
        let position = self.skip_spaces(position);
        (self.at(position) == Some('\n')).then_some(position + 1)
    }

    fn cell_end(&self, at: usize) -> bool {
        self.at(at) == Some('|') || self.row_end(at).is_some()
    }

    fn para(&mut self, at: usize) -> Parsed<Vec<Block>> {
        let (inlines, end) = self.many1_till_inline(at, |parser, at| parser.paragraph_end(at))?;
        if inlines.iter().all(|inline| *inline == Inline::Space) {
            return Ok((Vec::new(), end));
        }
        Ok((vec![Block::Para(inlines::trim(inlines))], end))
    }

    /// Whether a paragraph (or item, or unterminated emphasis) ends here.
    fn paragraph_end(&mut self, at: usize) -> Result<bool, Fail> {
        if self.whitespace_only_from[at.min(self.text.len())] {
            return Ok(true);
        }
        let newline = self.skip_spaces(at);
        if self.at(newline) != Some('\n') {
            return Ok(false);
        }
        self.paragraph_end_after_newline(newline)
    }

    /// The line after `newline` is blank or starts a list item, table,
    /// heading, rule, or nowiki block.
    fn paragraph_end_after_newline(&mut self, newline: usize) -> Result<bool, Fail> {
        if let Some(&known) = self.paragraph_end_memo.get(&newline) {
            return Ok(known);
        }
        let next = newline + 1;
        let ends = self.blankline(next).is_some()
            || self.any_list_item_ok(1, next)
            || match attempt(self.table_start(next)) {
                Ok(_) => true,
                Err(Fail::Empty) => false,
                Err(fail) => return Err(fail),
            }
            || self.header(next).is_some()
            || self.horizontal_rule(next).is_some()
            || self.nowiki(next).is_some();
        self.paragraph_end_memo.insert(newline, ends);
        Ok(ends)
    }

    // ----- inlines ------------------------------------------------------

    /// At least one inline, stopping where `end` matches (checked first).
    fn many1_till_inline(
        &mut self,
        at: usize,
        mut end: impl FnMut(&mut Self, usize) -> Result<bool, Fail>,
    ) -> Parsed<Vec<Inline>> {
        if end(self, at)? {
            return Err(Fail::Empty);
        }
        let (mut content, mut position) = self.inline(at)?;
        loop {
            if end(self, position)? {
                return Ok((content, position));
            }
            let (more, next) = self
                .inline(position)
                .map_err(|fail| after_consuming(fail, position))?;
            inlines::extend(&mut content, more);
            position = next;
        }
    }

    fn inline(&mut self, at: usize) -> Parsed<Vec<Inline>> {
        // Remembering words and spaces takes more than reading them again.
        if self
            .at(at)
            .is_some_and(|ch| ch.is_alphanumeric() || ch.is_whitespace())
        {
            return self.parse_inline(at);
        }
        if let Some(known) = self.inline_memo.get(&at) {
            return known.clone();
        }
        self.enter()?;
        let parsed = self.parse_inline(at);
        self.leave();
        if !matches!(parsed, Err(Fail::TooDeep)) {
            self.inline_memo.insert(at, parsed.clone());
        }
        parsed
    }

    fn parse_inline(&mut self, at: usize) -> Parsed<Vec<Inline>> {
        let Some(first) = self.at(at) else {
            return Err(Fail::Empty);
        };
        if let Some(found) = self.whitespace(at) {
            return Ok(found);
        }
        if first == '~' {
            if let Some(found) = uri::parse(self.text, at + 1) {
                return Ok((vec![Inline::Str(found.original)], found.end));
            }
            if let Some(escaped) = self.at(at + 1).filter(|c| !matches!(c, '\t' | '\n' | ' ')) {
                return Ok((vec![Inline::Str(escaped.to_string())], at + 2));
            }
        }
        if let Some(found) = self.link(at) {
            return Ok(found);
        }
        if self.starts_with(at, "{{{") {
            return self.inline_nowiki(at + 3);
        }
        if let Some(end) = self.placeholder(at) {
            return Ok((Vec::new(), end));
        }
        if let Some((image, end)) = self.image(at) {
            return Ok((vec![image], end));
        }
        if self.starts_with(at, "\\\\") {
            return Ok((vec![Inline::LineBreak], at + 2));
        }
        for (marker, wrap) in [
            ("**", Inline::Strong as fn(Vec<Inline>) -> Inline),
            ("//", Inline::Emph),
        ] {
            if !self.starts_with(at, marker) {
                continue;
            }
            match attempt(
                self.many1_till_inline(at + 2, |parser, at| Ok(parser.starts_with(at, marker))),
            ) {
                Ok((content, end)) => return Ok((vec![wrap(content)], end + 2)),
                Err(Fail::Empty) => {}
                Err(fail) => return Err(fail),
            }
            match attempt(self.many1_till_inline(at + 2, |parser, at| parser.paragraph_end(at))) {
                Ok((content, end)) => return Ok((vec![wrap(content)], end)),
                Err(Fail::Empty) => {}
                Err(fail) => return Err(fail),
            }
        }
        if SPECIAL_CHARS.contains(first) {
            return Ok((vec![Inline::Str(first.to_string())], at + 1));
        }
        if matches!(first, '\t' | '\n' | ' ') {
            return Err(Fail::Empty);
        }
        let mut end = at;
        while self
            .at(end)
            .is_some_and(|c| !matches!(c, '\t' | '\n' | ' ') && !SPECIAL_CHARS.contains(c))
        {
            end += 1;
        }
        let text: String = self.text[at..end].iter().collect();
        Ok((vec![Inline::Str(text)], end))
    }

    /// A lone newline or a run of spaces becomes one space.
    fn whitespace(&self, at: usize) -> Option<(Vec<Inline>, usize)> {
        if self.at(at) == Some('\n') && self.at(at + 1) != Some('\n') {
            return Some((vec![Inline::Space], at + 1));
        }
        let end = self.skip_spaces(at);
        (end > at).then(|| (vec![Inline::Space], end))
    }

    /// A bare URI or a `[[target|label]]` wiki link.
    fn link(&self, at: usize) -> Option<(Vec<Inline>, usize)> {
        if let Some(found) = uri::parse(self.text, at) {
            let link = Inline::Link(
                Attr::empty(),
                vec![Inline::Str(found.original)],
                Target {
                    url: found.target,
                    title: String::new(),
                },
            );
            return Some((vec![link], found.end));
        }
        if !self.starts_with(at, "[[") {
            return None;
        }
        let target_start = at + 2;
        let next = |marks: &[&'static str], from| self.marks.next_of(self.text, marks, from);
        let mut position = next(&["|", "]", "\n", "\r", "\t"], target_start)?;
        if !self.starts_with(position, "|") && !self.starts_with(position, "]]") {
            return None;
        }
        let target: String = self.text[target_start..position].iter().collect();
        let label = if self.at(position) == Some('|') {
            if let Some((image, end)) = self.image(position + 1) {
                position = end;
                vec![image]
            } else {
                let label_start = position + 1;
                position = next(&["]", "\n", "\r", "\t"], label_start)?;
                if !self.starts_with(position, "]]") {
                    return None;
                }
                vec![Inline::Str(
                    self.text[label_start..position].iter().collect(),
                )]
            }
        } else {
            vec![Inline::Str(target.clone())]
        };
        if !self.starts_with(position, "]]") {
            return None;
        }
        let link = Inline::Link(
            Attr::empty(),
            label,
            Target {
                url: target,
                title: String::new(),
            },
        );
        Some((vec![link], position + 2))
    }

    /// `{{src}}` or `{{src|alt}}`.
    fn image(&self, at: usize) -> Option<(Inline, usize)> {
        if !self.starts_with(at, "{{") {
            return None;
        }
        let source_start = at + 2;
        let next = |marks: &[&'static str], from| self.marks.next_of(self.text, marks, from);
        let source_end = next(&["|", "}", "\n", "\r", "\t"], source_start)?;
        let has_alt = self.at(source_end) == Some('|');
        let position = if has_alt {
            next(&["}", "\n", "\r", "\t"], source_end + 1)?
        } else {
            source_end
        };
        if !self.starts_with(position, "}}") {
            return None;
        }
        let source: String = self.text[source_start..source_end].iter().collect();
        let alt = if has_alt {
            self.text[source_end + 1..position].iter().collect()
        } else {
            String::new()
        };
        let image = Inline::Image(
            Attr::empty(),
            vec![Inline::Str(alt)],
            Target {
                url: source,
                title: String::new(),
            },
        );
        Some((image, position + 2))
    }

    /// Inline `{{{code}}}`; an unterminated one is a hard error.
    fn inline_nowiki(&self, at: usize) -> Parsed<Vec<Inline>> {
        let mut position = at;
        loop {
            if self.starts_with(position, "}}}") && self.at(position + 3).is_some_and(|c| c != '}')
            {
                let code: String = self.text[at..position].iter().collect();
                return Ok((vec![Inline::Code(Attr::empty(), code)], position + 3));
            }
            match self.at(position) {
                Some(c @ ('\n' | '\r')) => {
                    return Err(Fail::Consumed(ParseError {
                        position,
                        message: format!("unexpected {}", haskell_char(c)),
                    }));
                }
                None => {
                    return Err(Fail::Consumed(ParseError {
                        position,
                        message: "unexpected end of input".to_owned(),
                    }));
                }
                Some(_) => position += 1,
            }
        }
    }

    /// `<<<...>>>` placeholders are dropped. The first `>` after the opener
    /// must start the closing `>>>`.
    fn placeholder(&self, at: usize) -> Option<usize> {
        if !self.starts_with(at, "<<<") {
            return None;
        }
        let position = self.marks.next(self.text, ">", at + 3)?;
        self.starts_with(position, ">>>").then_some(position + 3)
    }
}

fn plain(inlines: Vec<Inline>) -> Vec<Block> {
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

fn cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}

fn haskell_char(c: char) -> String {
    match c {
        '\n' => "'\\n'".to_owned(),
        '\r' => "'\\r'".to_owned(),
        other => format!("'{other}'"),
    }
}
