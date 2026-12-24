//! Paragraph-level Haddock markup: haddock-library 1.11's `parseParas`.
//!
//! Every alternative backtracks on failure (Parsec `choice'`). Recursive
//! grammar rules that the reference applies once per list item, header or
//! paragraph are loops here, so long documents do not deepen the stack; only
//! indentation-nested paragraphs recurse, bounded by [`MAX_NESTING`].
use super::inline::{self, Source, literal, take_while_escaped};
use super::markup::{self, Doc, Example};
use super::{Failure, is_horizontal_space, is_space, table};

/// Deepest indentation-nested paragraph level read before failing cleanly.
/// Each level costs about 11 KiB of stack in debug builds; 128 levels fit a
/// default 2 MiB thread stack with margin. The reference reads deeper input.
pub(super) const MAX_NESTING: usize = 128;

/// `parseParas`: blank-line separated paragraphs.
pub(super) fn parse_paras(text: &[char], depth: usize) -> Result<Doc, Failure> {
    if depth > MAX_NESTING {
        return Err(Failure::TooDeep);
    }
    let mut parser = Parser {
        s: text,
        inline_source: Source::new(text),
        pos: 0,
        depth,
    };
    parser.empty_lines();
    let mut paragraphs = Vec::new();
    while let Some(doc) = parser.paragraph()? {
        paragraphs.push(doc);
        parser.empty_lines();
    }
    if parser.pos < text.len() {
        return Err(Failure::Unparsed);
    }
    Ok(markup::concat(paragraphs))
}

/// One paragraph-level element. A header line is returned separately because
/// a header absorbs the paragraph after it (`header` calls `paragraph`).
enum Step {
    Doc(Doc),
    Header(usize, Doc),
}

#[derive(Clone, Copy)]
enum ListKind {
    Bullet,
    Ordered,
    Definition,
}

enum Marker {
    Bullet,
    Ordered(i64),
    Definition(Doc),
}

struct Parser<'a> {
    s: &'a [char],
    /// The same text for inline markup.
    inline_source: Source<'a>,
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.pos).copied()
    }

    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_str(&mut self, lit: &str) -> bool {
        match literal(self.s, self.pos, lit) {
            Some(next) => {
                self.pos = next;
                true
            }
            None => false,
        }
    }

    fn eat_chars(&mut self, lit: &[char]) -> bool {
        if self.s[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn skip_horizontal_space(&mut self) {
        while self.peek().is_some_and(is_horizontal_space) {
            self.pos += 1;
        }
    }

    fn take_horizontal_space(&mut self) -> &[char] {
        let start = self.pos;
        self.skip_horizontal_space();
        &self.s[start..self.pos]
    }

    /// `takeLine`: the rest of the line; the newline (or end of input) is consumed.
    fn take_line(&mut self) -> Vec<char> {
        let start = self.pos;
        while self.peek().is_some_and(|ch| ch != '\n') {
            self.pos += 1;
        }
        let line = self.s[start..self.pos].to_vec();
        self.eat('\n');
        line
    }

    /// `nonEmptyLine`: a line with at least one non-space character.
    fn non_empty_line(&mut self) -> Option<Vec<char>> {
        let save = self.pos;
        let line = self.take_line();
        if line.iter().any(|ch| !is_space(*ch)) {
            Some(line)
        } else {
            self.pos = save;
            None
        }
    }

    fn empty_lines(&mut self) {
        loop {
            let save = self.pos;
            self.skip_horizontal_space();
            if !self.eat('\n') {
                self.pos = save;
                return;
            }
        }
    }

    fn digits(&mut self) -> Option<i64> {
        let start = self.pos;
        let mut value: i64 = 0;
        while let Some(digit) = self.peek().filter(char::is_ascii_digit) {
            value = value
                .wrapping_mul(10)
                .wrapping_add(i64::from(digit as u8 - b'0'));
            self.pos += 1;
        }
        (self.pos > start).then_some(value)
    }

    /// Run an alternative; restore the position when it does not match.
    fn attempt<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<Option<T>, Failure>,
    ) -> Result<Option<T>, Failure> {
        let save = self.pos;
        let result = parse(self)?;
        if result.is_none() {
            self.pos = save;
        }
        Ok(result)
    }

    fn paragraph(&mut self) -> Result<Option<Doc>, Failure> {
        let Some(step) = self.attempt(Self::paragraph_step)? else {
            return Ok(None);
        };
        let Step::Header(level, title) = step else {
            let Step::Doc(doc) = step else { unreachable!() };
            return Ok(Some(doc));
        };
        // `header`: `DocHeader h <> (try paragraph <|> DocEmpty)`, iterated.
        let mut headers = vec![(level, title)];
        let rest = loop {
            match self.attempt(Self::paragraph_step)? {
                None => break Doc::Empty,
                Some(Step::Doc(doc)) => break doc,
                Some(Step::Header(level, title)) => headers.push((level, title)),
            }
        };
        let mut doc = rest;
        for (level, title) in headers.into_iter().rev() {
            let header = Doc::Header {
                level,
                title: Box::new(title),
            };
            doc = markup::append(header, doc);
        }
        Ok(Some(doc))
    }

    fn paragraph_step(&mut self) -> Result<Option<Step>, Failure> {
        if let Some(doc) = self.attempt(|p| Ok(p.examples()))? {
            return Ok(Some(Step::Doc(doc)));
        }
        let save = self.pos;
        if let Some(doc) = table::parse(self.s, &mut self.pos)? {
            return Ok(Some(Step::Doc(doc)));
        }
        self.pos = save;
        let indent = self.take_indent();
        let after_indent = self.pos;
        macro_rules! alternative {
            ($parse:expr) => {
                if let Some(doc) = self.attempt($parse)? {
                    return Ok(Some(Step::Doc(doc)));
                }
            };
        }
        alternative!(|p| Ok(p.since()));
        alternative!(|p| p.list(&indent, ListKind::Bullet));
        alternative!(|p| p.list(&indent, ListKind::Ordered));
        alternative!(|p| Ok(p.birdtracks()));
        alternative!(|p| Ok(p.codeblock()));
        alternative!(|p| Ok(p.property()));
        if let Some((level, title)) = self.attempt(|p| Ok(p.header_line()))? {
            return Ok(Some(Step::Header(level, title)));
        }
        alternative!(|p| Ok(p.paragraph_starting_with_markdown_link()));
        alternative!(|p| p.list(&indent, ListKind::Definition));
        alternative!(|p| Ok(p.text_paragraph().map(markup::paragraph)));
        debug_assert_eq!(self.pos, after_indent);
        self.pos = save;
        Ok(None)
    }

    /// `takeIndent`: skip blank lines; return the next line's indentation.
    fn take_indent(&mut self) -> Vec<char> {
        loop {
            let indent = self.take_horizontal_space().to_vec();
            if !self.eat('\n') {
                return indent;
            }
        }
    }

    fn since(&mut self) -> Option<Doc> {
        if !self.eat_str("@since ") {
            return None;
        }
        self.digits()?;
        loop {
            let save = self.pos;
            if !(self.eat('.') && self.digits().is_some()) {
                self.pos = save;
                break;
            }
        }
        self.skip_horizontal_space();
        if self.eat('\n') || self.pos == self.s.len() {
            Some(Doc::Empty)
        } else {
            None
        }
    }

    /// `>>> expression` examples with result lines.
    fn examples(&mut self) -> Option<Doc> {
        self.empty_lines();
        let mut examples = Vec::new();
        loop {
            let save = self.pos;
            let prefix = self.take_horizontal_space().to_vec();
            if !self.eat_str(">>>") {
                self.pos = save;
                break;
            }
            let expression = self.take_line();
            let mut result = Vec::new();
            loop {
                let save = self.pos;
                self.skip_horizontal_space();
                let next_example = self.eat_str(">>>");
                self.pos = save;
                if next_example {
                    break;
                }
                let Some(line) = self.non_empty_line() else {
                    break;
                };
                let line = line.strip_prefix(prefix.as_slice()).unwrap_or(&line);
                let line: String = line.iter().collect();
                result.push(if line == "<BLANKLINE>" {
                    String::new()
                } else {
                    line
                });
            }
            examples.push(Example {
                expression: inline::strip(&expression).iter().collect(),
                result,
            });
        }
        (!examples.is_empty()).then_some(Doc::Examples(examples))
    }

    /// Bird-track code: lines starting with `>`.
    fn birdtracks(&mut self) -> Option<Doc> {
        let mut lines = Vec::new();
        loop {
            let save = self.pos;
            self.skip_horizontal_space();
            if !self.eat('>') {
                self.pos = save;
                break;
            }
            lines.push(self.take_line());
        }
        if lines.is_empty() {
            return None;
        }
        // `stripSpace`: drop one leading space when every line allows it.
        if lines
            .iter()
            .all(|line| line.first().is_none_or(|ch| *ch == ' '))
        {
            for line in &mut lines {
                if !line.is_empty() {
                    line.remove(0);
                }
            }
        }
        let code: Vec<String> = lines.iter().map(|line| line.iter().collect()).collect();
        Some(Doc::CodeBlock(Box::new(Doc::string(code.join("\n")))))
    }

    /// `@` on its own line through a line starting with `@`; markup inside
    /// is parsed.
    fn codeblock(&mut self) -> Option<Doc> {
        if !self.eat('@') {
            return None;
        }
        self.skip_horizontal_space();
        if !self.eat('\n') {
            return None;
        }
        let start = self.pos;
        let mut at_line_start = false;
        while let Some(ch) = self.peek() {
            if at_line_start && ch == '@' {
                break;
            }
            if !(at_line_start && is_space(ch)) {
                at_line_start = ch == '\n';
            }
            self.pos += 1;
        }
        let block = self.s[start..self.pos].to_vec();
        if !self.eat('@') {
            return None;
        }
        let block = drop_code_indent(block);
        Some(Doc::CodeBlock(Box::new(inline::parse_paragraph(&block))))
    }

    fn property(&mut self) -> Option<Doc> {
        if !self.eat_str("prop>") {
            return None;
        }
        let start = self.pos;
        while self.peek().is_some_and(|ch| ch != '\n') {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let text = inline::strip(&self.s[start..self.pos]).iter().collect();
        Some(Doc::Property(text))
    }

    fn header_line(&mut self) -> Option<(usize, Doc)> {
        let level = (1..=6)
            .rev()
            .find(|level| self.eat_str(&"=".repeat(*level)))?;
        self.skip_horizontal_space();
        let line = self.non_empty_line()?;
        Some((level, inline::parse_text(&line)))
    }

    /// `textParagraphThatStartsWithMarkdownLink`: keeps a leading `[label](url)`
    /// from being read as a definition-list term.
    fn paragraph_starting_with_markdown_link(&mut self) -> Option<Doc> {
        let (link, next) = inline::markdown_link(&self.inline_source, self.pos)?;
        self.pos = next;
        let save = self.pos;
        let spaces = !self.take_horizontal_space().is_empty();
        let newline = self.eat('\n');
        let whitespace = if spaces || newline { " " } else { "" };
        let rest = match self.text_paragraph() {
            Some(text) => markup::append(Doc::string(whitespace), text),
            None => {
                self.pos = save;
                Doc::Empty
            }
        };
        Some(markup::paragraph(markup::append(link, rest)))
    }

    fn text_paragraph(&mut self) -> Option<Doc> {
        let mut lines = Vec::new();
        while let Some(line) = self.non_empty_line() {
            lines.push(line);
        }
        if lines.is_empty() {
            return None;
        }
        Some(inline::parse_text(&lines.join(&'\n')))
    }

    fn marker(&mut self, kind: ListKind) -> Option<Marker> {
        match kind {
            ListKind::Bullet => (self.eat('*') || self.eat('-')).then_some(Marker::Bullet),
            ListKind::Ordered => {
                let save = self.pos;
                if self.eat('(') {
                    if let Some(index) = self.digits() {
                        if self.eat(')') {
                            return Some(Marker::Ordered(index));
                        }
                    }
                    self.pos = save;
                    return None;
                }
                let index = self.digits()?;
                if self.eat('.') {
                    Some(Marker::Ordered(index))
                } else {
                    self.pos = save;
                    None
                }
            }
            ListKind::Definition => {
                let save = self.pos;
                if !self.eat('[') {
                    return None;
                }
                let start = self.pos;
                let end = take_while_escaped(self.s, start, |ch| ch != ']' && ch != '\n');
                if end == start || self.s.get(end) != Some(&']') {
                    self.pos = save;
                    return None;
                }
                let label = inline::parse_text(&self.s[start..end]);
                self.pos = end + 1;
                self.eat(':');
                Some(Marker::Definition(label))
            }
        }
    }

    /// `unorderedList`, `orderedList` and `definitionList` with `innerList`
    /// and `more`: continuation lines, further items at any deeper
    /// indentation, and nested paragraphs after a blank line.
    fn list(&mut self, indent: &[char], kind: ListKind) -> Result<Option<Doc>, Failure> {
        let Some(mut marker) = self.marker(kind) else {
            return Ok(None);
        };
        let mut items = Vec::new();
        'items: loop {
            let mut lines = vec![self.take_line()];
            loop {
                let save = self.pos;
                if self.eat('\n') {
                    if let Some(nested) = self.indented_paragraphs(indent)? {
                        let contents = markup::append(item_contents(kind, &lines), nested);
                        items.push((marker, contents));
                        break 'items;
                    }
                }
                self.pos = save;
                if self.eat_chars(indent) {
                    while self.peek().is_some_and(is_space) {
                        self.pos += 1;
                    }
                    if let Some(next) = self.marker(kind) {
                        items.push((marker, item_contents(kind, &lines)));
                        marker = next;
                        continue 'items;
                    }
                }
                self.pos = save;
                match self.non_empty_line() {
                    Some(line) => lines.push(line),
                    None => {
                        items.push((marker, item_contents(kind, &lines)));
                        break 'items;
                    }
                }
            }
        }
        Ok(Some(match kind {
            ListKind::Bullet => Doc::UnorderedList(items.into_iter().map(|(_, doc)| doc).collect()),
            ListKind::Ordered => Doc::OrderedList(
                items
                    .into_iter()
                    .map(|(marker, doc)| match marker {
                        Marker::Ordered(index) => (index, doc),
                        _ => unreachable!("ordered list items carry an index"),
                    })
                    .collect(),
            ),
            ListKind::Definition => Doc::DefList(
                items
                    .into_iter()
                    .map(|(marker, doc)| match marker {
                        Marker::Definition(label) => (label, doc),
                        _ => unreachable!("definition list items carry a label"),
                    })
                    .collect(),
            ),
        }))
    }

    /// `indentedParagraphs`: paragraphs indented four columns past the list,
    /// re-parsed with that indentation removed.
    fn indented_paragraphs(&mut self, indent: &[char]) -> Result<Option<Doc>, Failure> {
        let mut prefix = indent.to_vec();
        prefix.extend([' '; 4]);
        let Some(text) = self.drop_front_of_para(&prefix) else {
            return Ok(None);
        };
        parse_paras(&text, self.depth + 1).map(Some)
    }

    /// `dropFrontOfPara`: as many fully indented paragraphs as possible. A
    /// paragraph followed by a non-indented line fails, falling back to the
    /// previous paragraph's trailing blank line.
    fn drop_front_of_para(&mut self, prefix: &[char]) -> Option<Vec<char>> {
        let mut text = Vec::new();
        let mut fallback: Option<(usize, usize)> = None;
        loop {
            let mut lines = 0;
            loop {
                let save = self.pos;
                if !self.eat_chars(prefix) {
                    break;
                }
                let start = self.pos;
                while self.peek().is_some_and(|ch| ch != '\n') {
                    self.pos += 1;
                }
                let line = &self.s[start..self.pos];
                if line.iter().all(|ch| is_space(*ch)) || !self.eat('\n') {
                    self.pos = save;
                    break;
                }
                text.extend_from_slice(line);
                text.push('\n');
                lines += 1;
            }
            if lines == 0 {
                // Only reached after a blank line: `nlList` succeeds there.
                let (pos, length) = fallback?;
                self.pos = pos;
                text.truncate(length);
                return Some(text);
            }
            let save = self.pos;
            self.skip_horizontal_space();
            if self.eat('\n') {
                text.push('\n');
                fallback = Some((self.pos, text.len()));
                continue;
            }
            self.pos = save;
            if self.pos == self.s.len() {
                return Some(text);
            }
            let (pos, length) = fallback?;
            self.pos = pos;
            text.truncate(length);
            return Some(text);
        }
    }
}

fn item_contents(kind: ListKind, lines: &[Vec<char>]) -> Doc {
    let mut text = lines.join(&'\n');
    while text.last() == Some(&'\n') {
        text.pop();
    }
    let doc = inline::parse_text(&text);
    match kind {
        ListKind::Bullet | ListKind::Ordered => markup::paragraph(doc),
        ListKind::Definition => doc,
    }
}

/// `codeblock`'s `dropSpaces`: when the closing `@` is indented, remove one
/// leading space from every line, unless some line does not start with one.
fn drop_code_indent(block: Vec<char>) -> Vec<char> {
    let lines: Vec<&[char]> = block.split(|ch| *ch == '\n').collect();
    if lines.last().and_then(|line| line.first()) != Some(&' ') {
        return block;
    }
    let mut out = Vec::with_capacity(block.len());
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        match line.first() {
            None => {}
            Some(' ') => out.extend_from_slice(&line[1..]),
            Some(_) => return block,
        }
    }
    out
}
