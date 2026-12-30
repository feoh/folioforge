//! Document layout for line-oriented writers.
//!
//! A [`Doc`] records where output may break, how it nests and where blank
//! lines are wanted; [`Doc::render`] then fills lines to a column limit.
//! Adjacent blank-line requests collapse, so writers can surround a block with
//! blank lines without knowing its neighbours. The tree is stored as a flat
//! token list, so rendering never recurses however deep the input nests.

use crate::layout::styles::{self, PREFIX_END, PREFIX_START};
use crate::layout::{holds_line, width as text_width};
use unicode_width::UnicodeWidthChar;

fn is_noncharacter(character: char) -> bool {
    let codepoint = character as u32;
    (0xfdd0..=0xfdef).contains(&codepoint) || codepoint & 0xfffe == 0xfffe
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String, usize),
    Space,
    CarriageReturn,
    NewLine,
    BlankLines(usize),
    /// Written only at the start of a line.
    AfterBreak(String),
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
                    .push(Token::Text(line.to_owned(), text_width(line)));
            }
        }
        doc
    }

    /// Literal text that treats Unicode noncharacters as zero-width.
    pub fn text_with_noncharacters_zero_width(text: &str) -> Self {
        let mut doc = Self::empty();
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                doc.tokens.push(Token::NewLine);
            }
            if !line.is_empty() {
                let noncharacter_width = line
                    .chars()
                    .filter(|character| is_noncharacter(*character))
                    .map(|character| UnicodeWidthChar::width(character).unwrap_or_default())
                    .sum::<usize>();
                let width = text_width(line).saturating_sub(noncharacter_width);
                doc.tokens.push(Token::Text(line.to_owned(), width));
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
                Token::Space | Token::CarriageReturn | Token::NewLine | Token::BlankLines(_) => {
                    self.tokens.remove(index);
                }
                Token::Text(text, width) => {
                    // Only line ends go: other white space is part of the text.
                    let kept = text.trim_end_matches('\n');
                    if kept.is_empty() {
                        self.tokens.remove(index);
                    } else {
                        if kept.len() < text.len() {
                            text.truncate(kept.len());
                            *width = text_width(text.as_str());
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

    /// Drop trailing spaces, breaks and blank lines, but keep the line ends that
    /// are part of the text.
    #[must_use]
    pub fn chomp_keeping_line_ends(mut self) -> Self {
        self.drop_last(|token| {
            matches!(
                token,
                Token::Space | Token::CarriageReturn | Token::BlankLines(_)
            )
        });
        self.drop_empty_scopes();
        self
    }

    /// Drop trailing layout requests while leaving literal text unchanged.
    #[must_use]
    pub fn chomp_layout(mut self) -> Self {
        let mut index = self.tokens.len();
        while index > 0 {
            index -= 1;
            match self.tokens[index] {
                Token::Pop => {}
                Token::Space | Token::CarriageReturn | Token::NewLine | Token::BlankLines(_) => {
                    self.tokens.remove(index);
                }
                _ => break,
            }
        }
        self.drop_empty_scopes();
        self
    }

    /// Drop leading layout spaces while leaving literal text unchanged.
    #[must_use]
    pub fn trim_start_layout(mut self) -> Self {
        let leading = self
            .tokens
            .iter()
            .take_while(|token| **token == Token::Space)
            .count();
        self.tokens.drain(..leading);
        self
    }

    fn drop_empty_scopes(&mut self) {
        while let Some(index) = self.tokens.windows(2).rposition(|pair| {
            matches!(pair[0], Token::PushPrefix(_) | Token::PushFlush) && pair[1] == Token::Pop
        }) {
            self.tokens.drain(index..index + 2);
        }
    }

    /// Turn the breakable spaces at both ends into literal ones, so that they
    /// are written also where a line starts or ends.
    #[must_use]
    pub fn with_literal_edge_spaces(mut self) -> Self {
        let is_space = |token: &&mut Token| **token == Token::Space;
        for token in self.tokens.iter_mut().take_while(is_space) {
            *token = Token::Text(" ".into(), 1);
        }
        for token in self.tokens.iter_mut().rev().take_while(is_space) {
            *token = Token::Text(" ".into(), 1);
        }
        self
    }

    /// Turn breakable spaces into literal ones, collapsing adjacent spaces.
    #[must_use]
    pub fn nowrap(mut self) -> Self {
        self.tokens
            .dedup_by(|next, token| *next == Token::Space && *token == Token::Space);
        for token in &mut self.tokens {
            if *token == Token::Space {
                *token = Token::Text(" ".into(), 1);
            }
        }
        self
    }

    /// Turn breakable spaces into literal ones without collapsing them.
    #[must_use]
    pub fn nowrap_preserving_spaces(mut self) -> Self {
        for token in &mut self.tokens {
            if *token == Token::Space {
                *token = Token::Text(" ".into(), 1);
            }
        }
        self
    }

    /// Turn the spaces that follow a matching text into line breaks.
    pub fn break_after(&mut self, matches: impl Fn(&str) -> bool) {
        let mut follows_match = false;
        for token in &mut self.tokens {
            match token {
                Token::Space if follows_match => {
                    *token = Token::NewLine;
                    follows_match = false;
                }
                Token::Text(text, _) => follows_match = matches(text),
                Token::AfterBreak(_) => {}
                _ => follows_match = false,
            }
        }
    }

    /// Width of the longest line when nothing wraps, counting every space.
    pub fn offset(&self) -> usize {
        let mut widest = 0;
        let mut column = 0;
        for token in &self.tokens {
            match token {
                Token::Text(_, width) => column += width,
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
            .map(text_width)
            .max()
            .unwrap_or(0)
    }

    pub fn render(&self, columns: Option<usize>) -> String {
        self.render_with(columns, None)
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

    /// Merge the breaks at the end into one line end, as Pandoc does. Line ends
    /// within text before them stay.
    #[must_use]
    pub fn merge_final_breaks(mut self) -> Self {
        let is_break =
            |token: &Token| matches!(token, Token::CarriageReturn | Token::BlankLines(_));
        if self
            .drop_last(|token| is_break(token) || *token == Token::Space)
            .any(|token| is_break(&token))
        {
            self.tokens.push(Token::CarriageReturn);
        }
        self
    }

    /// Drop trailing blank-line requests, also those at the end of nested scopes.
    #[must_use]
    pub fn chomp_nested_blank(mut self) -> Self {
        self.drop_last(|token| matches!(token, Token::BlankLines(_)));
        self
    }

    /// Remove the matching tokens at the end, also those of nested scopes.
    fn drop_last(&mut self, matches: impl Fn(&Token) -> bool) -> std::vec::IntoIter<Token> {
        let kept = self
            .tokens
            .iter()
            .rposition(|token| *token != Token::Pop && !matches(token))
            .map_or(0, |last| last + 1);
        let (scope_ends, dropped): (Vec<_>, Vec<_>) = self
            .tokens
            .drain(kept..)
            .partition(|token| *token == Token::Pop);
        self.tokens.extend(scope_ends);
        dropped.into_iter()
    }

    /// The blank line that the document asks for at its end, if it does.
    pub fn trailing_blank_line(&self) -> crate::layout::Doc {
        match self.tokens.iter().rev().find(|token| **token != Token::Pop) {
            Some(Token::BlankLines(count)) => crate::layout::blanklines(*count),
            _ => Default::default(),
        }
    }

    /// Render with every line prefix put between two marks, so that a
    /// caller that styles text can tell prefixes apart.
    pub(crate) fn render_marked(&self, columns: Option<usize>) -> String {
        self.render_with(columns, Some((PREFIX_START, PREFIX_END)))
    }

    fn render_with(&self, columns: Option<usize>, prefix_marks: Option<(char, char)>) -> String {
        let mut renderer = Renderer {
            prefix_marks,
            columns,
            output: String::new(),
            column: 0,
            newlines: 2,
            line_has_text: false,
            prefix: String::new(),
            scopes: Vec::new(),
        };
        renderer.run(&self.tokens);
        renderer.output
    }
}

impl From<Doc> for crate::layout::Doc {
    fn from(doc: Doc) -> Self {
        use crate::layout::{Node, flush, prefixed};
        let mut open: Vec<(Option<String>, Self)> = Vec::new();
        let mut current = Self::default();
        let mut tokens = doc.tokens.into_iter().peekable();
        let mut previous_is_space = false;
        while let Some(token) = tokens.next() {
            let current_is_space = matches!(&token, Token::Space);
            let next_is_space = matches!(tokens.peek(), Some(Token::Space));
            match token {
                // An empty text would count as the start of the line, and what
                // guards against roff requests there would be left out.
                Token::Text(text, _) if text.is_empty() => {}
                Token::Control(text) if text.is_empty() => {
                    if previous_is_space && next_is_space {
                        current.push(Node::Text(text));
                    }
                }
                // A template measures terminal sequences like text.
                Token::Text(text, 0) if styles::is_mark(&text) => {
                    current.push(Node::Sized(crate::layout::width(&text), text));
                }
                Token::Text(text, columns) if columns != crate::layout::width(&text) => {
                    current.push(Node::Sized(columns, text));
                }
                Token::Text(text, _) => current.push(Node::Text(text)),
                Token::Control(text) => current.push(styles::node(text)),
                Token::Space => current.push(Node::Space),
                Token::CarriageReturn => current.push(Node::Cr),
                Token::NewLine => current.push(Node::NewLine),
                Token::BlankLines(count) => current.push(Node::Blank(count)),
                Token::AfterBreak(text) => current.push(Node::AfterBreak(text)),
                Token::PushPrefix(prefix) => {
                    open.push((Some(prefix), std::mem::take(&mut current)));
                }
                Token::PushFlush => open.push((None, std::mem::take(&mut current))),
                Token::Pop => {
                    if let Some((prefix, mut outer)) = open.pop() {
                        outer.push(match prefix {
                            Some(prefix) => prefixed(&prefix, current),
                            None => flush(current),
                        });
                        current = outer;
                    }
                }
            }
            previous_is_space = current_is_space;
        }
        current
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

struct Renderer {
    prefix_marks: Option<(char, char)>,
    columns: Option<usize>,
    output: String,
    column: usize,
    /// Line ends written since the last text; the start counts as two.
    newlines: usize,
    /// Whether the line has text, which can be of no width.
    line_has_text: bool,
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
                        .find(|token| match token {
                            Token::Pop => false,
                            Token::Control(sequence) => !sequence.is_empty(),
                            _ => true,
                        })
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
                    } else if self.column > 0 || self.line_has_text {
                        self.write(" ", 1);
                    }
                }
                Token::CarriageReturn => {
                    if self.newlines == 0 {
                        self.newline();
                    }
                }
                Token::NewLine => {
                    let next = tokens[index..]
                        .iter()
                        .find(|token| !matches!(token, Token::Space | Token::CarriageReturn));
                    match next {
                        // It merges with the blank line.
                        Some(Token::BlankLines(_)) => {}
                        // The last one of a scope is a break like others.
                        None | Some(Token::Pop) if self.newlines > 0 => {}
                        _ => self.newline(),
                    }
                }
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
                        self.write(text, text_width(text.as_str()));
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
            }
        }
    }

    fn indent(&mut self) {
        if self.column == 0 && !self.prefix.is_empty() {
            self.output.extend(self.prefix_marks.map(|marks| marks.0));
            self.output.push_str(&self.prefix);
            self.output.extend(self.prefix_marks.map(|marks| marks.1));
            self.column = text_width(self.prefix.as_str());
        }
    }

    fn write(&mut self, text: &str, width: usize) {
        self.indent();
        self.output.push_str(text);
        self.column += width;
        self.newlines = 0;
        self.line_has_text |= holds_line(text);
    }

    fn newline(&mut self) {
        let prefix = self.prefix.trim_end();
        if self.column == 0 && !prefix.is_empty() {
            self.output.extend(self.prefix_marks.map(|marks| marks.0));
            self.output.push_str(prefix);
            self.output.extend(self.prefix_marks.map(|marks| marks.1));
        }
        self.output.push('\n');
        self.column = 0;
        self.newlines += 1;
        self.line_has_text = false;
    }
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
            Token::Text(_, text_width) => width += text_width,
            Token::Space | Token::CarriageReturn | Token::NewLine | Token::BlankLines(_) => break,
            Token::AfterBreak(_) | Token::Control(_) => {}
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
    fn empty_control_between_spaces_preserves_both_template_spaces() {
        let fragment = Doc::from("raw")
            .then(Doc::space())
            .then(Doc::control(""))
            .then(Doc::space())
            .then("line");
        assert_eq!(crate::layout::Doc::from(fragment).render(None), "raw  line");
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
    fn chomp_reaches_into_nested_scopes() {
        let doc = Doc::text("a").then(Doc::blank()).nest(2).then(Doc::cr());
        assert_eq!(doc.chomp().then("b").render(Some(72)), "  ab");
    }

    #[test]
    fn layout_chomp_preserves_literal_trailing_spaces() {
        let doc = Doc::text("a  ")
            .then(Doc::space())
            .then(Doc::cr())
            .then(Doc::blank());
        assert_eq!(doc.chomp_layout().render(Some(72)), "a  ");
    }

    #[test]
    fn layout_trim_preserves_literal_leading_spaces() {
        let doc = Doc::space().then(Doc::text("  a")).then(Doc::space());
        assert_eq!(doc.trim_start_layout().chomp_layout().render(None), "  a");
    }
}
