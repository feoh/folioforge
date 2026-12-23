//! DokuWiki block rules, in Pandoc 3.14's order of precedence:
//! horizontal rule, heading, list, indented code, quote, `<code>`/`<file>`,
//! `<HTML>`/`<PHP>`, table, then paragraph.
use super::builder::{Inlines, plain};
use super::reader::{MAX_NESTING, ParseFailure, Parser};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, Row, Table, TableBody, TableFoot, TableHead,
};

type BlockResult = Result<Option<(Vec<Block>, usize)>, ParseFailure>;

enum QuoteElement {
    Line(Inlines),
    Code(Block),
    Nested(Block),
}

fn is_space_char(ch: Option<char>) -> bool {
    matches!(ch, Some(' ' | '\t'))
}

impl Parser {
    pub(super) fn document(&mut self) -> Result<Vec<Block>, ParseFailure> {
        let mut blocks = Vec::new();
        let mut at = 0;
        while let Some((parsed, next)) = self.block(at)? {
            blocks.extend(parsed);
            at = next;
        }
        if self.chars[at..]
            .iter()
            .all(|ch| super::uri::is_haskell_space(*ch))
        {
            Ok(blocks)
        } else {
            Err(ParseFailure {
                at,
                message: "unexpected input; expecting block",
            })
        }
    }

    fn block(&mut self, at: usize) -> BlockResult {
        let parsed = if let Some(next) = self.blanklines(at) {
            Some((Vec::new(), next))
        } else if let Some(parsed) = self.block_element(at)? {
            Some(parsed)
        } else {
            self.para(at)
        };
        Ok(parsed.map(|(blocks, next)| (blocks, self.blanklines(next).unwrap_or(next))))
    }

    /// `skipMany1 blankline`: one or more lines holding only spaces/tabs.
    pub(super) fn blanklines(&self, at: usize) -> Option<usize> {
        let mut next = self.blankline(at)?;
        while let Some(after) = self.blankline(next) {
            next = after;
        }
        Some(next)
    }

    pub(super) fn blankline(&self, at: usize) -> Option<usize> {
        let mut position = at;
        while is_space_char(self.at(position)) {
            position += 1;
        }
        (self.at(position) == Some('\n')).then_some(position + 1)
    }

    /// `eol`: a newline, or the end of input.
    pub(super) fn eol(&self, at: usize) -> Option<usize> {
        match self.at(at) {
            Some('\n') => Some(at + 1),
            None => Some(at),
            Some(_) => None,
        }
    }

    pub(super) fn block_element(&mut self, at: usize) -> BlockResult {
        let single =
            |parsed: Option<(Block, usize)>| parsed.map(|(block, next)| (vec![block], next));
        if let Some(parsed) = single(self.horizontal_rule(at))
            .or_else(|| single(self.header(at)))
            .or_else(|| single(self.list(at, 2)))
            .or_else(|| single(self.indented_code(at)))
            .or_else(|| single(self.quote(at, 0)))
            .or_else(|| single(self.code_tag(at)))
            .or_else(|| single(self.raw_block(at)))
        {
            return Ok(Some(parsed));
        }
        Ok(self.table(at)?.map(|(block, next)| (vec![block], next)))
    }

    fn horizontal_rule(&self, at: usize) -> Option<(Block, usize)> {
        let mut position = at;
        while self.at(position) == Some('-') {
            position += 1;
        }
        if position - at < 4 {
            return None;
        }
        self.eol(position).map(|next| (Block::HorizontalRule, next))
    }

    fn header(&mut self, at: usize) -> Option<(Block, usize)> {
        if at > 0 && self.at(at - 1) != Some('\n') {
            return None;
        }
        let mut position = at;
        while self.at(position) == Some('=') {
            position += 1;
        }
        let level = position - at;
        if level == 0 || level >= 7 || !self.closings.occurs_from(&self.chars, "==", position) {
            return None;
        }
        let mut content = Inlines::default();
        loop {
            if self.at(position) == Some('=') && self.at(position + 1) == Some('=') {
                while self.at(position) == Some('=') {
                    position += 1;
                }
                break;
            }
            let (inline, next) = self.inline(position)?;
            content.append(inline);
            position = next;
        }
        Some((
            Block::Header(7 - level as i64, Attr::empty(), content.trimmed().0),
            position,
        ))
    }

    /// A bullet (`*`) or ordered (`-`) list whose items start after `indent`
    /// spaces; deeper items nest under the preceding item.
    fn list(&mut self, at: usize, indent: usize) -> Option<(Block, usize)> {
        if indent / 2 > MAX_NESTING {
            return None;
        }
        if let Some((items, next)) = self.list_items(at, indent, '*') {
            return Some((Block::BulletList(items), next));
        }
        self.list_items(at, indent, '-').map(|(items, next)| {
            let attributes = ListAttributes {
                start: 1,
                style: ListNumberStyle::DefaultStyle,
                delimiter: ListNumberDelimiter::DefaultDelim,
            };
            (Block::OrderedList(attributes, items), next)
        })
    }

    fn list_items(
        &mut self,
        at: usize,
        indent: usize,
        marker: char,
    ) -> Option<(Vec<Vec<Block>>, usize)> {
        let mut items = Vec::new();
        let mut position = at;
        while let Some((mut blocks, mut next)) = self.list_item(position, indent, marker) {
            while let Some((nested, after)) = self.list(next, indent + 2) {
                blocks.push(nested);
                next = after;
            }
            items.push(blocks);
            position = next;
        }
        (!items.is_empty()).then_some((items, position))
    }

    /// `indent` spaces, at most one extra space, the marker and a space.
    fn list_item(&mut self, at: usize, indent: usize, marker: char) -> Option<(Vec<Block>, usize)> {
        if !(at..at + indent).all(|index| self.at(index) == Some(' ')) {
            return None;
        }
        let mut position = at + indent;
        if self.at(position) == Some(' ') {
            position += 1;
        }
        if self.at(position) != Some(marker) || self.at(position + 1) != Some(' ') {
            return None;
        }
        self.mixed_line(position + 2)
    }

    /// Inline text up to the end of the line, where complete `<code>`/`<file>`
    /// tags split the text into separate code blocks (list item contents).
    fn mixed_line(&mut self, at: usize) -> Option<(Vec<Block>, usize)> {
        let mut blocks = Vec::new();
        let mut position = at;
        let mut first = true;
        loop {
            if !first && let Some(next) = self.eol(position) {
                return Some((blocks, next));
            }
            first = false;
            if let Some((code, next)) = self.code_tag(position) {
                blocks.push(code);
                position = next;
                continue;
            }
            let (first, mut next) = self.inline_prime(position)?;
            let mut text = first;
            while let Some((inline, after)) = self.inline_prime(next) {
                text.append(inline);
                next = after;
            }
            blocks.extend(plain(text));
            position = next;
        }
    }

    fn indented_code(&self, at: usize) -> Option<(Block, usize)> {
        let mut code = String::new();
        let mut position = at;
        while self.starts_with(position, "  ") {
            let start = position + 2;
            let mut end = start;
            while self.at(end).is_some_and(|ch| ch != '\n') {
                end += 1;
            }
            code.push_str(&self.slice(start, end));
            code.push('\n');
            position = self.eol(end).unwrap_or(end);
        }
        (position > at).then(|| (Block::CodeBlock(Attr::empty(), code), position))
    }

    /// `>`-prefixed lines. Consecutive text lines at one depth join into a
    /// single `Plain` with hard line breaks; deeper prefixes open nested
    /// quotes. Reference quirk: a text group directly followed by a
    /// `<code>`/`<file>` line is discarded.
    fn quote(&mut self, at: usize, level: usize) -> Option<(Block, usize)> {
        if self.at(at) != Some('>') {
            return None;
        }
        if level >= MAX_NESTING {
            return None;
        }
        let depth = level + 1;
        let (first, mut position) = self.quote_element(at + 1, depth)?;
        let mut elements = vec![first];
        loop {
            let prefix_end = position + depth;
            if !(position..prefix_end).all(|index| self.at(index) == Some('>')) {
                break;
            }
            let Some((element, next)) = self.quote_element(prefix_end, depth) else {
                break;
            };
            elements.push(element);
            position = next;
        }
        let mut blocks = Vec::new();
        let mut text: Option<Inlines> = None;
        for element in elements {
            match element {
                QuoteElement::Line(line) => match text.as_mut() {
                    Some(text) => {
                        text.append(Inlines::one(Inline::LineBreak));
                        text.append(line);
                    }
                    None => text = Some(line),
                },
                QuoteElement::Code(code) => {
                    text = None;
                    blocks.push(code);
                }
                QuoteElement::Nested(nested) => {
                    blocks.extend(text.take().and_then(plain));
                    blocks.push(nested);
                }
            }
        }
        blocks.extend(text.and_then(plain));
        Some((Block::BlockQuote(blocks), position))
    }

    /// One line after the quote prefix. A further `>` commits to a nested
    /// quote: when that fails, so does the enclosing quote (Pandoc consumed
    /// the `>` without backtracking).
    fn quote_element(&mut self, at: usize, depth: usize) -> Option<(QuoteElement, usize)> {
        if self.at(at) == Some('>') {
            return self
                .quote(at, depth)
                .map(|(nested, next)| (QuoteElement::Nested(nested), next));
        }
        let mut start = at;
        while is_space_char(self.at(start)) {
            start += 1;
        }
        if let Some((code, mut next)) = self.code_tag(start) {
            while is_space_char(self.at(next)) {
                next += 1;
            }
            if self.at(next) == Some('\n') {
                next += 1;
            }
            return Some((QuoteElement::Code(code), next));
        }
        self.quote_line(start)
            .map(|(line, next)| (QuoteElement::Line(line), next))
    }

    /// The rest of a quote line; it must not be empty.
    fn quote_line(&mut self, at: usize) -> Option<(Inlines, usize)> {
        let (mut line, mut position) = self.inline_prime(at)?;
        loop {
            if let Some(next) = self.eol(position) {
                return Some((line.trimmed(), next));
            }
            let (inline, next) = self.inline_prime(position)?;
            line.append(inline);
            position = next;
        }
    }

    /// `<code lang>…</code>` or `<file lang name>…</file>`.
    pub(super) fn code_tag(&self, at: usize) -> Option<(Block, usize)> {
        self.code_like(at, "code")
            .or_else(|| self.code_like(at, "file"))
    }

    fn code_like(&self, at: usize, tag: &str) -> Option<(Block, usize)> {
        if self.at(at) != Some('<') || !self.starts_with(at + 1, tag) {
            return None;
        }
        let mut position = at + 1 + tag.chars().count();
        let mut classes = Vec::new();
        if is_space_char(self.at(position)) {
            let start = position + 1;
            position = start;
            while self.at(position).is_some_and(|ch| ch != ' ' && ch != '>') {
                position += 1;
            }
            let language = self.slice(start, position);
            if language != "-" {
                classes.push(language);
            }
        }
        while self.at(position)? != '>' {
            position += 1;
        }
        let content_start = self.skip_opening_line_end(position + 1)?;
        let closing = format!("</{tag}>");
        let end = self.find(content_start, &closing)?;
        let attr = Attr {
            classes,
            ..Attr::empty()
        };
        Some((
            Block::CodeBlock(attr, self.slice(content_start, end)),
            end + closing.chars().count(),
        ))
    }

    /// `optional (manyTill spaceChar eol)` without backtracking: spaces must
    /// be followed by the end of the line, otherwise the whole tag fails.
    fn skip_opening_line_end(&self, at: usize) -> Option<usize> {
        let mut position = at;
        while is_space_char(self.at(position)) {
            position += 1;
        }
        match self.eol(position) {
            Some(next) => Some(next),
            None if position == at => Some(at),
            None => None,
        }
    }

    /// `<HTML>…</HTML>` (raw HTML) or `<PHP>…</PHP>` (wrapped as PHP in HTML).
    fn raw_block(&self, at: usize) -> Option<(Block, usize)> {
        for (open, close, php) in [("<HTML>", "</HTML>", false), ("<PHP>", "</PHP>", true)] {
            if !self.starts_with(at, open) {
                continue;
            }
            let start = self.skip_opening_line_end(at + open.len())?;
            let end = self.find(start, close)?;
            let content = self.slice(start, end);
            let text = if php {
                format!("<?php {content} ?>")
            } else {
                content
            };
            return Some((Block::RawBlock("html".into(), text), end + close.len()));
        }
        None
    }

    /// Rows of `|` or `^` cells. A first row opened with `^` is the header.
    ///
    /// Reference recovery: a row's first cell must reach another separator,
    /// otherwise the document fails; a later unterminated cell ends the row
    /// and the rest of the line is dropped. Column count follows the first row.
    fn table(&mut self, at: usize) -> Result<Option<(Block, usize)>, ParseFailure> {
        let Some(first_separator) = self.at(at).filter(|ch| matches!(ch, '|' | '^')) else {
            return Ok(None);
        };
        let mut rows: Vec<Vec<Vec<Block>>> = Vec::new();
        let mut alignments = Vec::new();
        let mut position = at;
        while matches!(self.at(position), Some('|' | '^')) {
            let (first, alignment, mut next) = self.table_cell(position)?;
            let mut cells = vec![first];
            let mut row_alignments = vec![alignment];
            while let Ok((cell, alignment, after)) = self.table_cell(next) {
                cells.push(cell);
                row_alignments.push(alignment);
                next = after;
            }
            if rows.is_empty() {
                alignments = row_alignments;
            }
            while self.at(next).is_some_and(|ch| ch != '\n') {
                next += 1;
            }
            rows.push(cells);
            position = self.eol(next).unwrap_or(next);
        }
        let width = rows.first().map_or(0, Vec::len);
        let filled = |given: usize| crate::table_fill::row_width(given, width);
        let to_row = |cells: Vec<Vec<Block>>| Row {
            attr: Attr::empty(),
            cells: (0..filled(cells.len()))
                .zip(cells.into_iter().chain(std::iter::repeat_with(Vec::new)))
                .map(|(_, blocks)| blocks)
                .map(|blocks| Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks,
                })
                .collect(),
        };
        let mut rows = rows.into_iter();
        let head_rows = if first_separator == '^' {
            rows.next().map(to_row).into_iter().collect()
        } else {
            Vec::new()
        };
        let table = Table {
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
                body_rows: rows.map(to_row).collect(),
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        };
        Ok(Some((Block::Table(Box::new(table)), position)))
    }

    /// One cell starting at its separator and ending before the next one,
    /// with the column alignment its padding implies when in the first row:
    /// a leading whitespace token of two or more spaces aligns right, a
    /// trailing one aligns left, both center.
    fn table_cell(&mut self, at: usize) -> Result<(Vec<Block>, Alignment, usize), ParseFailure> {
        let mut content = Inlines::default();
        let mut position = at + 1;
        let mut leading_padding = None;
        let mut trailing_padding = 0;
        while !matches!(self.at(position), Some('|' | '^')) {
            if let Some((_, code_end)) = self.code_tag(position) {
                return Err(ParseFailure {
                    at: code_end,
                    message: "unexpected code block in table cell; expecting inline",
                });
            }
            let Some((inline, next)) = self.inline_prime(position) else {
                let failed_at = if self.at(position) == Some('\n') {
                    position + 1
                } else {
                    position
                };
                return Err(ParseFailure {
                    at: failed_at,
                    message: "unterminated table cell; expecting inline",
                });
            };
            let padding = if inline.0 == [Inline::Space] && is_space_char(self.at(position)) {
                next - position
            } else {
                0
            };
            leading_padding.get_or_insert(padding);
            trailing_padding = padding;
            content.append(inline);
            position = next;
        }
        let alignment = match (leading_padding.unwrap_or(0) >= 2, trailing_padding >= 2) {
            (true, true) => Alignment::Center,
            (true, false) => Alignment::Right,
            (false, true) => Alignment::Left,
            (false, false) => Alignment::Default,
        };
        Ok((
            plain(content.trimmed()).into_iter().collect(),
            alignment,
            position,
        ))
    }

    fn para(&mut self, at: usize) -> Option<(Vec<Block>, usize)> {
        let (mut content, mut position) = self.inline(at)?;
        while !self.paragraph_ends(position) {
            let (inline, next) = self.inline(position)?;
            content.append(inline);
            position = next;
        }
        let blocks = if content.0.iter().all(|inline| *inline == Inline::Space) {
            Vec::new()
        } else {
            vec![Block::Para(content.trimmed().0)]
        };
        Some((blocks, position))
    }

    fn paragraph_ends(&mut self, at: usize) -> bool {
        let mut position = at;
        while let Some(next) = self.blankline(position) {
            position = next;
        }
        while is_space_char(self.at(position)) {
            position += 1;
        }
        if self.at(position).is_none() {
            return true;
        }
        let Some(after_blank) = self.blankline(at) else {
            return self.code_tag(at).is_some();
        };
        if self.blankline(after_blank).is_some() {
            return true;
        }
        matches!(self.block_element(after_blank), Ok(Some(_))) || self.code_tag(at).is_some()
    }
}
