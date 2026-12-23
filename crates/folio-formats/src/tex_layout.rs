//! Document layout for line-oriented writers.
//!
//! A [`Doc`] records where output may break, how it nests and where blank
//! lines are wanted; [`Doc::render`] then fills lines to a column limit.
//! Adjacent blank-line requests collapse, so writers can surround a block with
//! blank lines without knowing its neighbours. The tree is stored as a flat
//! token list, so rendering never recurses however deep the input nests.

use std::borrow::Cow;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String, usize),
    Space,
    CarriageReturn,
    NewLine,
    BlankLines(usize),
    /// Written only at the start of a line.
    AfterBreak(String),
    /// Written only if more output follows on the same line.
    BeforeNonBlank(Doc),
    /// Lines occupying a fixed-width column.
    Block(usize, Vec<String>),
    PushPrefix(String),
    PushFlush,
    Pop,
    /// A zero-width control sequence.
    Control(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    tokens: Vec<Token>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockAlign {
    Left,
    Center,
    Right,
}

impl From<&str> for Doc {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl From<String> for Doc {
    fn from(text: String) -> Self {
        Self::text(&text)
    }
}

impl Doc {
    pub fn empty() -> Self {
        Self::default()
    }

    fn single(token: Token) -> Self {
        Self {
            tokens: vec![token],
        }
    }

    /// Literal text; newlines in it are kept.
    pub fn text(text: &str) -> Self {
        let mut doc = Self::empty();
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                doc.tokens.push(Token::NewLine);
            }
            if !line.is_empty() {
                doc.tokens
                    .push(Token::Text(line.to_owned(), UnicodeWidthStr::width(line)));
            }
        }
        doc
    }

    /// A space that may become a line break.
    pub fn space() -> Self {
        Self::single(Token::Space)
    }

    /// A line break unless already at the start of a line.
    pub fn cr() -> Self {
        Self::single(Token::CarriageReturn)
    }

    /// At least one blank line, shared with neighbouring requests.
    pub fn blank() -> Self {
        Self::blanks(1)
    }

    pub fn blanks(count: usize) -> Self {
        Self::single(Token::BlankLines(count))
    }

    pub fn after_break(text: &str) -> Self {
        Self::single(Token::AfterBreak(text.to_owned()))
    }

    pub fn before_non_blank(doc: Doc) -> Self {
        Self::single(Token::BeforeNonBlank(doc))
    }

    /// Text that takes no room on the line.
    pub fn zero_width(text: &str) -> Self {
        Self::single(Token::Text(text.to_owned(), 0))
    }

    pub fn control(sequence: &str) -> Self {
        Self::single(Token::Control(sequence.to_owned()))
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn push(&mut self, other: impl Into<Doc>) {
        self.tokens.append(&mut other.into().tokens);
    }

    #[must_use]
    pub fn then(mut self, other: impl Into<Doc>) -> Self {
        self.push(other);
        self
    }

    /// Put `other` on a new line below, unless either side is empty.
    #[must_use]
    pub fn above(self, other: impl Into<Doc>) -> Self {
        self.joined(Token::CarriageReturn, other.into())
    }

    /// Like [`Doc::above`], with a blank line between.
    #[must_use]
    pub fn above_blank(self, other: impl Into<Doc>) -> Self {
        self.joined(Token::BlankLines(1), other.into())
    }

    fn joined(mut self, token: Token, mut other: Doc) -> Self {
        if other.is_empty() {
            return self;
        }
        if !self.is_empty() {
            self.tokens.push(token);
        }
        self.tokens.append(&mut other.tokens);
        self
    }

    /// Start each line with `prefix`, trimmed on otherwise blank lines.
    #[must_use]
    pub fn prefixed(self, prefix: &str) -> Self {
        self.scoped(Token::PushPrefix(prefix.to_owned()))
    }

    #[must_use]
    pub fn nest(self, columns: usize) -> Self {
        self.prefixed(&" ".repeat(columns))
    }

    /// Ignore all enclosing prefixes.
    #[must_use]
    pub fn flush(self) -> Self {
        self.scoped(Token::PushFlush)
    }

    fn scoped(mut self, open: Token) -> Self {
        if self.is_empty() {
            return self;
        }
        self.tokens.insert(0, open);
        self.tokens.push(Token::Pop);
        self
    }

    #[must_use]
    pub fn hang(self, columns: usize, start: impl Into<Doc>) -> Self {
        start.into().then(self.nest(columns))
    }

    #[must_use]
    pub fn inside(self, open: impl Into<Doc>, close: impl Into<Doc>) -> Self {
        open.into().then(self).then(close)
    }

    /// Drop leading blank-line requests.
    #[must_use]
    pub fn trim_blank(mut self) -> Self {
        while matches!(self.tokens.first(), Some(Token::BlankLines(_))) {
            self.tokens.remove(0);
        }
        self
    }

    /// Drop trailing blank-line requests only.
    #[must_use]
    pub fn chomp_blank(mut self) -> Self {
        while matches!(self.tokens.last(), Some(Token::BlankLines(_))) {
            self.tokens.pop();
        }
        self
    }

    /// Drop trailing spaces, breaks and blank lines.
    #[must_use]
    pub fn chomp(mut self) -> Self {
        let mut index = self.tokens.len();
        while index > 0 {
            index -= 1;
            match &mut self.tokens[index] {
                Token::Pop => {}
                Token::Space
                | Token::CarriageReturn
                | Token::NewLine
                | Token::BlankLines(_)
                | Token::BeforeNonBlank(_) => {
                    self.tokens.remove(index);
                }
                Token::Text(text, width) => {
                    let kept = text.trim_end();
                    if kept.is_empty() {
                        self.tokens.remove(index);
                    } else {
                        if kept.len() < text.len() {
                            text.truncate(kept.len());
                            *width = UnicodeWidthStr::width(text.as_str());
                        }
                        break;
                    }
                }
                _ => break,
            }
        }
        self.drop_empty_scopes();
        self
    }

    fn drop_empty_scopes(&mut self) {
        while let Some(index) = self.tokens.windows(2).rposition(|pair| {
            matches!(pair[0], Token::PushPrefix(_) | Token::PushFlush) && pair[1] == Token::Pop
        }) {
            self.tokens.drain(index..index + 2);
        }
    }

    /// Turn breakable spaces into literal ones.
    #[must_use]
    pub fn nowrap(mut self) -> Self {
        for token in &mut self.tokens {
            if *token == Token::Space {
                *token = Token::Text(" ".into(), 1);
            }
        }
        self
    }

    /// Turn the spaces that follow a matching text into line breaks.
    pub fn break_after(&mut self, matches: impl Fn(&str) -> bool) {
        for index in 1..self.tokens.len() {
            if self.tokens[index] == Token::Space
                && let Token::Text(text, _) = &self.tokens[index - 1]
                && matches(text)
            {
                self.tokens[index] = Token::NewLine;
            }
        }
    }

    /// Width of the longest line when nothing wraps.
    pub fn width(&self) -> usize {
        self.render(None)
            .split('\n')
            .map(UnicodeWidthStr::width)
            .max()
            .unwrap_or(0)
    }

    /// Like [`Doc::width`], but counting every space of a run.
    pub fn offset(&self) -> usize {
        let mut widest = 0;
        let mut column = 0;
        for token in &self.tokens {
            match token {
                Token::Text(_, width) | Token::Block(width, _) => column += width,
                Token::Space => column += 1,
                Token::CarriageReturn | Token::NewLine | Token::BlankLines(_) => column = 0,
                _ => {}
            }
            widest = widest.max(column);
        }
        widest
    }

    /// Width of the longest line when every space breaks.
    pub fn min_width(&self) -> usize {
        self.render(Some(0))
            .split('\n')
            .map(UnicodeWidthStr::width)
            .max()
            .unwrap_or(0)
    }

    /// Fill the document into a column of the given width. Columns next to
    /// each other render side by side.
    pub fn block(self, width: usize, align: BlockAlign) -> Self {
        let width = width.max(1);
        let rendered = self.chomp().render(Some(width));
        let mut lines = Vec::new();
        for line in rendered.split('\n') {
            for piece in split_to_width(line, width) {
                let gap = width.saturating_sub(UnicodeWidthStr::width(piece));
                let left = match align {
                    BlockAlign::Left => 0,
                    BlockAlign::Center => gap / 2,
                    BlockAlign::Right => gap,
                };
                lines.push(format!("{}{piece}", " ".repeat(left)));
            }
        }
        Self::single(Token::Block(width, lines))
    }

    /// A column repeating `text` on every line of its neighbours.
    pub fn lines(lines: Vec<String>, width: usize) -> Self {
        Self::single(Token::Block(width, lines))
    }

    pub fn height(&self) -> usize {
        self.tokens
            .iter()
            .map(|token| match token {
                Token::Block(_, lines) => lines.len(),
                _ => 1,
            })
            .max()
            .unwrap_or(0)
    }

    pub fn render(&self, columns: Option<usize>) -> String {
        self.render_with(columns, "", "")
    }

    /// Whether the document asks for a line end after its last text.
    pub fn ends_line(&self) -> bool {
        self.tokens
            .iter()
            .rev()
            .find(|token| **token != Token::Pop)
            .is_some_and(|token| {
                matches!(
                    token,
                    Token::CarriageReturn | Token::NewLine | Token::BlankLines(_)
                )
            })
    }

    /// Render with every line prefix put between two markers, so that a
    /// caller that styles text can tell prefixes apart.
    pub fn render_with(&self, columns: Option<usize>, open: &str, close: &str) -> String {
        let mut renderer = Renderer {
            prefix_marks: (open.to_owned(), close.to_owned()),
            columns,
            output: String::new(),
            column: 0,
            newlines: 2,
            prefix: String::new(),
            scopes: Vec::new(),
        };
        renderer.run(&self.tokens);
        renderer.output
    }
}

pub fn concat(docs: impl IntoIterator<Item = Doc>) -> Doc {
    let mut result = Doc::empty();
    for doc in docs {
        result.push(doc);
    }
    result
}

/// Join the non-empty documents with `separator`.
pub fn join(docs: impl IntoIterator<Item = Doc>, separator: &Doc) -> Doc {
    let mut result = Doc::empty();
    for (index, doc) in docs.into_iter().enumerate() {
        if index > 0 {
            result.push(separator.clone());
        }
        result.push(doc);
    }
    result
}

/// Stack the non-empty documents on separate lines.
pub fn stack(docs: impl IntoIterator<Item = Doc>) -> Doc {
    docs.into_iter().fold(Doc::empty(), Doc::above)
}

fn split_to_width(line: &str, width: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut used = 0;
    for (index, ch) in line.char_indices() {
        let ch_width = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + ch_width > width && index > start {
            pieces.push(&line[start..index]);
            start = index;
            used = 0;
        }
        used += ch_width;
    }
    pieces.push(&line[start..]);
    pieces
}

struct Renderer {
    prefix_marks: (String, String),
    columns: Option<usize>,
    output: String,
    column: usize,
    /// Line ends written since the last text; the start counts as two.
    newlines: usize,
    prefix: String,
    scopes: Vec<String>,
}

impl Renderer {
    fn run(&mut self, tokens: &[Token]) {
        let mut index = 0;
        while let Some(token) = tokens.get(index) {
            index += 1;
            match token {
                Token::Text(text, width) => self.write(text, *width),
                Token::Control(sequence) => self.output.push_str(sequence),
                Token::Space => {
                    let mut next = index;
                    while matches!(tokens.get(next), Some(Token::Space)) {
                        next += 1;
                    }
                    index = next;
                    let ends_line = tokens[next..]
                        .iter()
                        .find(|token| !matches!(token, Token::Pop))
                        .is_none_or(|token| {
                            matches!(
                                token,
                                Token::CarriageReturn | Token::NewLine | Token::BlankLines(_)
                            )
                        });
                    if ends_line {
                        continue;
                    }
                    let needed = self.column + 1 + unbreakable_width(&tokens[next..]);
                    if self.columns.is_some_and(|columns| needed > columns) {
                        if self.column > 0 {
                            self.newline();
                        }
                    } else if self.column > 0 {
                        self.write(" ", 1);
                    }
                }
                Token::CarriageReturn => {
                    if self.newlines == 0 {
                        self.newline();
                    }
                }
                Token::NewLine => self.newline(),
                Token::BlankLines(count) => {
                    let mut wanted = *count;
                    while let Some(Token::BlankLines(_) | Token::CarriageReturn) = tokens.get(index)
                    {
                        if let Token::BlankLines(more) = &tokens[index] {
                            wanted = wanted.max(*more);
                        }
                        index += 1;
                    }
                    if !self.output.is_empty() {
                        while self.newlines <= wanted {
                            self.newline();
                        }
                    }
                }
                Token::AfterBreak(text) => {
                    if self.newlines > 0 {
                        self.write(text, UnicodeWidthStr::width(text.as_str()));
                    }
                }
                Token::BeforeNonBlank(doc) => {
                    if continues_line(&tokens[index..]) {
                        self.run(&doc.tokens);
                    }
                }
                Token::PushPrefix(prefix) => {
                    self.scopes.push(self.prefix.clone());
                    self.prefix.push_str(prefix);
                }
                Token::PushFlush => {
                    self.scopes.push(std::mem::take(&mut self.prefix));
                }
                Token::Pop => {
                    if let Some(prefix) = self.scopes.pop() {
                        self.prefix = prefix;
                    }
                }
                Token::Block(_, _) => {
                    let mut end = index;
                    while matches!(tokens.get(end), Some(Token::Block(..))) {
                        end += 1;
                    }
                    self.columns_side_by_side(&tokens[index - 1..end]);
                    index = end;
                }
            }
        }
    }

    fn columns_side_by_side(&mut self, blocks: &[Token]) {
        let columns: Vec<(usize, &Vec<String>)> = blocks
            .iter()
            .filter_map(|token| match token {
                Token::Block(width, lines) => Some((*width, lines)),
                _ => None,
            })
            .collect();
        let height = columns.iter().map(|(_, lines)| lines.len()).max();
        let outer = self.prefix.clone();
        let offset = self
            .column
            .saturating_sub(UnicodeWidthStr::width(outer.as_str()));
        self.prefix.push_str(&" ".repeat(offset));
        for row in 0..height.unwrap_or(0) {
            if row > 0 {
                self.newline();
            }
            let mut text = String::new();
            for (width, lines) in &columns {
                let cell: Cow<'_, str> = lines.get(row).map_or("".into(), |line| line.into());
                text.push_str(&cell);
                let gap = width.saturating_sub(UnicodeWidthStr::width(cell.as_ref()));
                text.push_str(&" ".repeat(gap));
            }
            let text = text.trim_end();
            if !text.is_empty() {
                self.write(text, UnicodeWidthStr::width(text));
            }
        }
        self.prefix = outer;
    }

    fn indent(&mut self) {
        if self.column == 0 && !self.prefix.is_empty() {
            self.output.push_str(&self.prefix_marks.0);
            self.output.push_str(&self.prefix);
            self.output.push_str(&self.prefix_marks.1);
            self.column = UnicodeWidthStr::width(self.prefix.as_str());
        }
    }

    fn write(&mut self, text: &str, width: usize) {
        self.indent();
        self.output.push_str(text);
        self.column += width;
        self.newlines = 0;
    }

    fn newline(&mut self) {
        let prefix = self.prefix.trim_end();
        if self.column == 0 && !prefix.is_empty() {
            self.output.push_str(&self.prefix_marks.0);
            self.output.push_str(prefix);
            self.output.push_str(&self.prefix_marks.1);
        }
        self.output.push('\n');
        self.column = 0;
        self.newlines += 1;
    }
}

fn continues_line(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .find(|token| {
            !matches!(
                token,
                Token::Pop | Token::PushPrefix(_) | Token::PushFlush | Token::Control(_)
            )
        })
        .is_some_and(|token| match token {
            Token::Text(text, _) => !text.starts_with(char::is_whitespace),
            Token::Block(..) => true,
            _ => false,
        })
}

/// Width of the text up to the next place where the line may break. A nested
/// scope counts as empty, however long its first word is.
fn unbreakable_width(tokens: &[Token]) -> usize {
    let mut width = 0;
    let mut depth = 0usize;
    for token in tokens {
        match token {
            Token::PushPrefix(_) | Token::PushFlush => depth += 1,
            Token::Pop if depth == 0 => break,
            Token::Pop => depth -= 1,
            _ if depth > 0 => {}
            Token::Text(_, text_width) | Token::Block(text_width, _) => width += text_width,
            Token::Space | Token::CarriageReturn | Token::NewLine | Token::BlankLines(_) => break,
            Token::AfterBreak(_) | Token::BeforeNonBlank(_) | Token::Control(_) => {}
        }
    }
    width
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Doc {
        join(text.split(' ').map(Doc::text), &Doc::space())
    }

    #[test]
    fn fills_lines_and_indents_continuations() {
        let doc = words("one two three four").hang(2, "- ");
        assert_eq!(doc.render(Some(11)), "- one two\n  three\n  four");
        assert_eq!(doc.render(None), "- one two three four");
    }

    #[test]
    fn blank_line_requests_collapse_and_disappear_at_the_start() {
        let doc = Doc::blank()
            .then("a")
            .then(Doc::blank())
            .then(Doc::cr())
            .then(Doc::blank())
            .then("b");
        assert_eq!(doc.render(Some(72)), "a\n\nb");
    }

    #[test]
    fn prefixes_are_trimmed_on_blank_lines_and_ignored_when_flush() {
        let doc = Doc::text("a\n\nb")
            .above(Doc::text("c").flush())
            .prefixed("> ");
        assert_eq!(doc.render(Some(72)), "> a\n>\n> b\nc");
    }

    #[test]
    fn a_nested_scope_does_not_count_towards_the_wrapping_width() {
        let doc = words("aaaa b").then(words("longword x").nest(2));
        assert_eq!(doc.render(Some(8)), "aaaa blongword\n  x");
    }

    #[test]
    fn columns_render_side_by_side() {
        let doc = words("a b c")
            .block(3, BlockAlign::Left)
            .then(Doc::text("|").block(1, BlockAlign::Left))
            .then(words("x").block(3, BlockAlign::Right));
        assert_eq!(doc.render(Some(72)), "a b|  x\nc");
    }

    #[test]
    fn chomp_reaches_into_nested_scopes() {
        let doc = Doc::text("a").then(Doc::blank()).nest(2).then(Doc::cr());
        assert_eq!(doc.chomp().then("b").render(Some(72)), "  ab");
    }
}
