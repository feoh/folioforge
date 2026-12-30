//! Line layout for text writers: a document is a sequence of [`Node`]s whose
//! breaks collapse and whose spaces wrap only once the final width is known.
//!
//! The semantics follow the `doclayout` library, because Pandoc's writers
//! state their output in those terms.

pub mod blocks;
pub mod grid;
mod punctuation;
pub(crate) mod references;
pub(crate) mod styles;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns occupied by one line of text; control characters take none. A first
/// character without width takes one, unless it is a format character.
pub fn width(text: &str) -> usize {
    let columns: usize = text
        .split(char::is_control)
        .map(UnicodeWidthStr::width)
        .sum();
    columns + leading_mark_width(text)
}

/// The column that Pandoc counts for a first character without width.
pub(crate) fn leading_mark_width(text: &str) -> usize {
    let first = text.chars().next();
    let counts = first.is_some_and(|ch| UnicodeWidthChar::width(ch) == Some(0) && holds_line(text));
    usize::from(counts)
}

/// Whether a space after this text at the start of a line is kept. Pandoc
/// takes text that starts with a format or control character for no text at
/// all, but not other text without width, such as a combining mark.
pub(crate) fn holds_line(text: &str) -> bool {
    text.chars().next().is_some_and(|ch| {
        !ch.is_control()
            && !matches!(ch,
            '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
            | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}'
            | '\u{fe0f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0001}' | '\u{e0020}'..='\u{e007f}')
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Text without line breaks.
    Text(String),
    /// Text that is laid out already, with its line breaks. Many small nodes
    /// take several times the memory.
    Lines(String),
    /// Text without line breaks that counts as this many columns.
    Sized(usize, String),
    /// The start of the style of this number, or the end of the last one.
    Style(Option<usize>),
    /// A rectangle placed beside neighbouring rectangles.
    Rect(usize, Vec<String>),
    /// A string repeated down the height of the neighbouring rectangles.
    Fill(String),
    /// Every line of the contents starts with the prefix.
    Prefixed(String, Doc),
    /// Dropped when nothing but a break follows.
    BeforeNonBlank(Doc),
    /// Ignores the enclosing prefixes.
    Flush(Doc),
    /// A space at which the line may be broken.
    Space,
    /// Printed only at the start of a line.
    AfterBreak(String),
    /// A line break unless already at the start of a line.
    Cr,
    /// An unconditional line break.
    NewLine,
    /// At least this many blank lines.
    Blank(usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc(Vec<Node>);

/// Concatenate documents and string slices.
macro_rules! cat {
    ($($part:expr),* $(,)?) => {{
        let mut whole = $crate::layout::Doc::default();
        $(whole.push($part);)*
        whole
    }};
}
pub(crate) use cat;

impl From<Node> for Doc {
    fn from(node: Node) -> Self {
        Self(vec![node])
    }
}
impl From<&str> for Doc {
    fn from(source: &str) -> Self {
        text(source)
    }
}
impl From<String> for Doc {
    fn from(source: String) -> Self {
        text(&source)
    }
}
impl From<&String> for Doc {
    fn from(source: &String) -> Self {
        text(source)
    }
}
impl From<char> for Doc {
    fn from(source: char) -> Self {
        text(source.encode_utf8(&mut [0; 4]))
    }
}

/// Literal text; its line breaks are kept.
pub fn text(source: &str) -> Doc {
    let mut nodes = Vec::new();
    for (index, line) in source.split('\n').enumerate() {
        if index > 0 {
            nodes.push(Node::NewLine);
        }
        if !line.is_empty() {
            nodes.push(Node::Text(line.to_owned()));
        }
    }
    Doc(nodes)
}
pub fn space() -> Doc {
    Node::Space.into()
}
pub fn cr() -> Doc {
    Node::Cr.into()
}
pub fn blankline() -> Doc {
    Node::Blank(1).into()
}
pub fn blanklines(count: usize) -> Doc {
    Node::Blank(count).into()
}
pub fn prefixed(prefix: &str, contents: impl Into<Doc>) -> Doc {
    let mut contents = contents.into();
    if contents.is_empty() {
        return contents;
    }
    contents.0.shrink_to_fit();
    Node::Prefixed(prefix.to_owned(), contents).into()
}
pub fn nest(columns: usize, contents: impl Into<Doc>) -> Doc {
    prefixed(&" ".repeat(columns), contents)
}
/// `marker` followed by contents whose later lines are indented.
pub fn hang(columns: usize, marker: impl Into<Doc>, contents: impl Into<Doc>) -> Doc {
    cat![marker, nest(columns, contents)]
}
/// `marker` and a space before contents whose later lines are indented as far.
/// A line that has no room for the space breaks there.
pub fn hang_after_space(marker: &str, contents: impl Into<Doc>) -> Doc {
    cat![marker, space(), nest(width(marker) + 1, contents)]
}
pub fn flush(contents: impl Into<Doc>) -> Doc {
    Node::Flush(contents.into()).into()
}
pub fn before_non_blank(contents: impl Into<Doc>) -> Doc {
    Node::BeforeNonBlank(contents.into()).into()
}
pub fn after_break(contents: &str) -> Doc {
    Node::AfterBreak(contents.to_owned()).into()
}
pub fn fill(contents: &str) -> Doc {
    Node::Fill(contents.to_owned()).into()
}

/// Join the non-empty documents with a line break.
pub fn vcat(docs: impl IntoIterator<Item = Doc>) -> Doc {
    join(docs, &cr())
}
/// Join the non-empty documents with a blank line.
pub fn vsep(docs: impl IntoIterator<Item = Doc>) -> Doc {
    join(docs, &blankline())
}
/// Join the non-empty documents with a space.
pub fn hsep(docs: impl IntoIterator<Item = Doc>) -> Doc {
    join(docs, &space())
}
fn join(docs: impl IntoIterator<Item = Doc>, separator: &Doc) -> Doc {
    let mut whole = Doc::default();
    for doc in docs {
        if doc.is_empty() {
            continue;
        }
        if !whole.is_empty() {
            whole.push(separator.clone());
        }
        whole.push(doc);
    }
    whole
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Justify {
    Left,
    Right,
    Center,
}

/// A rectangle of the given width; longer lines are wrapped, then cut.
pub fn rect(justify: Justify, columns: usize, contents: &Doc) -> Doc {
    let columns = if columns == 0 && !contents.is_empty() {
        1
    } else {
        columns
    };
    let rendered = contents.render(Some(columns));
    let mut lines = Vec::new();
    let mut source: Vec<&str> = rendered.split('\n').collect();
    if source.last().is_some_and(|line| line.is_empty()) {
        source.pop();
    }
    let pieces = source.into_iter().flat_map(|line| chop(columns, line));
    let pieces = if contents.has_styles() {
        // Styles end with each piece, so that the padding stays plain.
        styles::balanced_lines(pieces)
    } else {
        pieces.map(str::to_owned).collect()
    };
    for piece in pieces {
        let missing = columns.saturating_sub(width(&piece));
        let pad = match justify {
            Justify::Left => 0,
            Justify::Right => missing,
            Justify::Center => missing / 2,
        };
        lines.push(format!("{}{piece}", " ".repeat(pad)));
    }
    Node::Rect(columns, lines).into()
}

fn chop(columns: usize, line: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut used = 0;
    for (index, ch) in line.char_indices() {
        // A combining mark adds nothing to the letter before it.
        let size = if index > start {
            UnicodeWidthChar::width(ch).unwrap_or(0)
        } else {
            width(&line[index..index + ch.len_utf8()])
        };
        if used + size > columns && index > start {
            pieces.push(&line[start..index]);
            start = index;
            used = 0;
        }
        used += size;
    }
    pieces.push(&line[start..]);
    pieces
}

impl Doc {
    pub fn push(&mut self, part: impl Into<Doc>) {
        let mut part = part.into().0;
        if part.len() > self.0.len() {
            // The longer list keeps its place in memory.
            part.splice(..0, self.0.drain(..));
            self.0 = part;
        } else {
            self.0.append(&mut part);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn nodes(&self) -> &[Node] {
        &self.0
    }
    pub fn nodes_mut(&mut self) -> &mut Vec<Node> {
        &mut self.0
    }

    /// Drop trailing spaces and breaks.
    pub fn chomp(mut self) -> Doc {
        while let Some(last) = self.0.last_mut() {
            match last {
                Node::Space | Node::Cr | Node::NewLine | Node::Blank(_) => {
                    self.0.pop();
                }
                Node::Prefixed(_, inner) => {
                    *inner = std::mem::take(inner).chomp();
                    if inner.is_empty() {
                        self.0.pop();
                        continue;
                    }
                    break;
                }
                _ => break,
            }
        }
        self
    }

    /// Drop what is laid out after the text, but keep line feeds that end the
    /// text itself.
    pub fn chomp_after_line_feeds(mut self) -> Doc {
        while let Some(last) = self.0.last_mut() {
            match last {
                Node::Space | Node::Cr | Node::Blank(_) => {
                    self.0.pop();
                }
                Node::Prefixed(_, inner) => {
                    *inner = std::mem::take(inner).chomp_after_line_feeds();
                    if !inner.is_empty() {
                        break;
                    }
                    self.0.pop();
                }
                _ => break,
            }
        }
        self
    }

    /// Drop trailing breaks, but keep a space that counts for the width.
    pub fn chomp_breaks(mut self) -> Doc {
        while let Some(Node::Cr | Node::NewLine | Node::Blank(_)) = self.0.last() {
            self.0.pop();
        }
        match self.0.last() {
            Some(Node::Space) => self,
            _ => self.chomp(),
        }
    }

    /// Drop leading breaks.
    pub fn nestle(mut self) -> Doc {
        let leading = self
            .0
            .iter()
            .take_while(|node| matches!(node, Node::Blank(_) | Node::NewLine))
            .count();
        self.0.drain(..leading);
        self
    }

    /// Like [`Self::nestle`], but line ends of the text stay unless a blank
    /// line comes before them.
    pub fn trim_start_blanks(self) -> Doc {
        if matches!(self.0.first(), Some(Node::Blank(_))) {
            self.nestle()
        } else {
            self
        }
    }

    /// Whether the document ends by closing a line.
    pub fn ends_line(&self) -> bool {
        self.0
            .iter()
            .rev()
            .find(|node| **node != Node::Space)
            .is_some_and(|node| matches!(node, Node::Cr | Node::NewLine | Node::Blank(_)))
    }

    /// Make the layout spaces at the end literal, so that they are written.
    pub fn keep_trailing_spaces(&mut self) {
        let trailing = self
            .0
            .iter()
            .rev()
            .take_while(|node| **node == Node::Space)
            .count();
        if trailing > 0 {
            self.0.truncate(self.0.len() - trailing);
            self.0.push(Node::Text(" ".repeat(trailing)));
        }
    }

    /// Drop leading layout spaces.
    pub fn trim_start(&mut self) {
        let leading = self
            .0
            .iter()
            .take_while(|node| **node == Node::Space)
            .count();
        self.0.drain(..leading);
    }

    /// Drop leading nodes that are nothing but a literal space and say how many.
    pub fn trim_start_text_spaces(&mut self) -> usize {
        let leading = self
            .0
            .iter()
            .take_while(|node| matches!(node, Node::Text(text) if text == " "))
            .count();
        self.0.drain(..leading);
        leading
    }

    /// Rewrite the text itself, leaving the layout alone.
    pub fn replace_in_text(&mut self, from: &str, to: &str) {
        self.rewrite_text(from, to, false);
    }

    /// Like [`Self::replace_in_text`], but lines break where the old text
    /// would.
    pub fn replace_keeping_width(&mut self, from: &str, to: &str) {
        self.rewrite_text(from, to, true);
    }

    fn rewrite_text(&mut self, from: &str, to: &str, keep_width: bool) {
        for node in &mut self.0 {
            match node {
                Node::Text(text) if keep_width && text.contains(from) => {
                    *node = Node::Sized(width(text), text.replace(from, to));
                }
                Node::Text(text) | Node::Lines(text) | Node::Sized(_, text) => {
                    *text = text.replace(from, to);
                }
                Node::Prefixed(_, inner) | Node::Flush(inner) | Node::BeforeNonBlank(inner) => {
                    inner.rewrite_text(from, to, keep_width);
                }
                _ => {}
            }
        }
    }

    /// Lay the document out now, unless its surroundings make a difference to
    /// more than the prefix of its lines. A space only makes none if lines are
    /// not `wrapped`.
    pub fn laid_out(self, wrapped: bool) -> Doc {
        fn is_settled(nodes: &[Node], wrapped: bool) -> bool {
            nodes.iter().all(|node| match node {
                Node::Text(text) => !text.contains('\n'),
                Node::Prefixed(_, inner) => is_settled(&inner.0, wrapped),
                Node::Lines(_)
                | Node::Sized(..)
                | Node::Style(_)
                | Node::Cr
                | Node::NewLine
                | Node::Blank(_) => true,
                Node::Rect(..)
                | Node::Fill(_)
                | Node::BeforeNonBlank(_)
                | Node::Flush(_)
                | Node::AfterBreak(_) => false,
                Node::Space => !wrapped,
            })
        }
        let is_text = |node: Option<&Node>| matches!(node, Some(Node::Text(_) | Node::Lines(_)));
        if !is_text(self.0.first()) || !is_text(self.0.last()) || !is_settled(&self.0, wrapped) {
            return self;
        }
        let mut lines = self.render(None);
        lines.shrink_to_fit();
        Doc(vec![Node::Lines(lines)])
    }

    /// Forbid line breaks at the spaces outside nested prefixes.
    pub fn nowrap(mut self) -> Doc {
        for node in &mut self.0 {
            if *node == Node::Space {
                *node = Node::Text(" ".into());
            }
        }
        self
    }

    /// Forbid line breaks at all spaces, however deeply nested.
    pub fn nowrap_nested(self) -> Doc {
        let mut doc = self.nowrap();
        for node in &mut doc.0 {
            if let Node::Prefixed(_, inner) | Node::Flush(inner) | Node::BeforeNonBlank(inner) =
                node
            {
                *inner = std::mem::take(inner).nowrap_nested();
            }
        }
        doc
    }

    /// Width of the widest line when nothing is wrapped. Spaces that a break
    /// would swallow still count.
    pub fn offset(&self) -> usize {
        self.measure(false)
    }
    /// Width of the widest line when every space is a break.
    pub fn min_offset(&self) -> usize {
        self.measure(true)
    }
    fn measure(&self, break_at_spaces: bool) -> usize {
        let mut measure = Measure {
            break_at_spaces,
            widest: 0,
            column: 0,
            prefix: 0,
        };
        measure.run(&self.0);
        measure.widest
    }

    /// The text itself, laid out without wrapping and without marks of styles.
    pub(crate) fn plain_text(&self) -> String {
        let text = self.render(None);
        if self.has_styles() {
            styles::without_marks(&text)
        } else {
            text
        }
    }

    /// Whether the text has marks. Otherwise its control characters are its own.
    fn has_styles(&self) -> bool {
        self.0.iter().any(|node| match node {
            Node::Style(_) => true,
            Node::Sized(_, text) => styles::is_mark(text),
            Node::Rect(_, lines) => lines.iter().any(|line| styles::has_style(line)),
            Node::Prefixed(_, inner) | Node::BeforeNonBlank(inner) | Node::Flush(inner) => {
                inner.has_styles()
            }
            _ => false,
        })
    }

    /// Lay the document out, wrapping at `columns` when given.
    pub fn render(&self, columns: Option<usize>) -> String {
        let mut state = Layout {
            output: String::new(),
            prefix: String::new(),
            use_prefix: true,
            columns,
            column: 0,
            newlines: 2,
            line_has_text: false,
            styles: Vec::new(),
            styles_on: 0,
        };
        let leading = self
            .0
            .iter()
            .take_while(|node| **node == Node::Space)
            .count();
        if columns.is_some() {
            state.run(&self.0);
        } else {
            state.run(&self.0[leading..]);
        }
        state.output
    }
}

struct Measure {
    break_at_spaces: bool,
    widest: usize,
    column: usize,
    prefix: usize,
}

impl Measure {
    fn run(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Text(text) | Node::Fill(text) => self.advance(width(text)),
                Node::Lines(text) => {
                    for (index, line) in text.split('\n').enumerate() {
                        if index > 0 {
                            self.column = 0;
                        }
                        if !line.is_empty() {
                            self.advance(width(line));
                        }
                    }
                }
                Node::Rect(size, _) | Node::Sized(size, _) => self.advance(*size),
                Node::Space if !self.break_at_spaces || self.column == 0 => self.advance(1),
                Node::Space | Node::Cr | Node::NewLine | Node::Blank(_) => self.column = 0,
                Node::Prefixed(prefix, inner) => {
                    self.prefix += width(prefix);
                    self.run(&inner.0);
                    self.prefix -= width(prefix);
                }
                Node::Flush(inner) => {
                    let outer = std::mem::take(&mut self.prefix);
                    self.run(&inner.0);
                    self.prefix = outer;
                }
                Node::BeforeNonBlank(_) | Node::AfterBreak(_) | Node::Style(_) => {}
            }
        }
    }

    fn advance(&mut self, size: usize) {
        if self.column == 0 {
            self.column = self.prefix;
        }
        self.column += size;
        self.widest = self.widest.max(self.column);
    }
}

struct Layout {
    output: String,
    prefix: String,
    use_prefix: bool,
    columns: Option<usize>,
    column: usize,
    /// Line breaks printed since the last text.
    newlines: usize,
    /// Whether text was emitted on the current line, including zero-width text.
    line_has_text: bool,
    /// The open styles, and how many of them this line has turned on.
    styles: Vec<usize>,
    styles_on: usize,
}

/// Merge each run of breaks and spaces into the break that wins. The nodes are
/// borrowed, since they can hold most of the document.
fn normalize(nodes: &[Node]) -> Vec<&Node> {
    let mut result: Vec<&Node> = Vec::with_capacity(nodes.len());
    for node in nodes {
        let merged = match (result.last().copied(), node) {
            (Some(last @ Node::Blank(a)), Node::Blank(b)) => Some(if a >= b { last } else { node }),
            (Some(last @ (Node::Blank(_) | Node::NewLine | Node::Cr)), Node::Space | Node::Cr)
            | (Some(last @ Node::Blank(_)), Node::NewLine)
            | (Some(last @ Node::Space), Node::Space) => Some(last),
            (Some(Node::NewLine | Node::Cr | Node::Space), Node::Blank(_))
            | (Some(Node::Space), Node::NewLine | Node::Cr) => Some(node),
            _ => None,
        };
        if merged.is_some() {
            result.pop();
        }
        result.push(merged.unwrap_or(node));
    }
    match result.last() {
        Some(Node::Space) => {
            result.pop();
        }
        Some(Node::NewLine | Node::Blank(_)) => {
            result.pop();
            result.push(&Node::Cr);
        }
        _ => {}
    }
    result
}

fn starts_blank(node: &Node) -> bool {
    match node {
        Node::Text(text)
        | Node::Lines(text)
        | Node::Sized(_, text)
        | Node::Fill(text)
        | Node::AfterBreak(text) => text.chars().next().is_some_and(char::is_whitespace),
        Node::Rect(_, lines) => lines.iter().all(|line| line.trim().is_empty()),
        Node::Prefixed(_, inner) | Node::BeforeNonBlank(inner) | Node::Flush(inner) => {
            inner.0.first().is_some_and(starts_blank)
        }
        Node::Style(_) => false,
        Node::Space | Node::Cr | Node::NewLine | Node::Blank(_) => true,
    }
}

fn leading_width(nodes: &[&Node]) -> usize {
    let mut total = 0;
    for node in nodes {
        match node {
            Node::Space | Node::Cr | Node::NewLine | Node::Blank(_) => break,
            Node::Text(text) => total += width(text),
            Node::Sized(size, _) => total += size,
            Node::Lines(text) => {
                total += width(text.split('\n').next().unwrap_or_default());
                if text.contains('\n') {
                    break;
                }
            }
            Node::Rect(size, _) => total += size,
            Node::Fill(border) => total += width(border),
            Node::Prefixed(..)
            | Node::BeforeNonBlank(_)
            | Node::Flush(_)
            | Node::AfterBreak(_)
            | Node::Style(_) => {}
        }
    }
    total
}

impl Layout {
    fn run(&mut self, nodes: &[Node]) {
        let nodes = normalize(nodes);
        let mut index = 0;
        while index < nodes.len() {
            let rest = &nodes[index + 1..];
            match nodes[index] {
                Node::Text(text) => self.text(text),
                // The marks around a prefix are nothing to see: a line with
                // nothing else in it is still empty.
                Node::Sized(0, text) if styles::is_prefix_mark(text) => self.output.push_str(text),
                Node::Sized(size, text) => self.sized_text(*size, text),
                Node::Style(number) => self.style(*number),
                Node::Lines(text) => {
                    for (index, line) in text.split('\n').enumerate() {
                        if index > 0 {
                            self.newline();
                        }
                        if !line.is_empty() {
                            self.text(line);
                        }
                    }
                }
                Node::Prefixed(prefix, inner) => {
                    let outer = self.prefix.len();
                    self.prefix.push_str(prefix);
                    self.run(&inner.0);
                    self.prefix.truncate(outer);
                }
                Node::Flush(inner) => {
                    let outer = std::mem::replace(&mut self.use_prefix, false);
                    self.run(&inner.0);
                    self.use_prefix = outer;
                }
                Node::BeforeNonBlank(inner) => {
                    if rest.first().is_some_and(|next| !starts_blank(next)) {
                        self.run(&inner.0);
                    }
                }
                Node::Blank(count) => {
                    while self.newlines <= *count {
                        self.newline();
                    }
                }
                Node::Cr => {
                    if self.newlines == 0 {
                        self.newline();
                    }
                }
                Node::NewLine => self.newline(),
                Node::AfterBreak(text) => {
                    if self.newlines > 0 {
                        self.text(text);
                    }
                }
                Node::Space => {
                    if self
                        .columns
                        .is_some_and(|limit| self.column + 1 + leading_width(rest) > limit)
                    {
                        // Keep Pandoc's initial break, but don't add another after a prior block.
                        if self.column > 0
                            || self.line_has_text
                            || self.output.is_empty()
                            || !self.prefix.is_empty()
                        {
                            self.newline();
                        }
                    } else if self.column > 0 || self.line_has_text {
                        self.text(" ");
                    }
                }
                Node::Rect(..) | Node::Fill(_) => {
                    let count = nodes[index..]
                        .iter()
                        .take_while(|node| matches!(node, Node::Rect(..) | Node::Fill(_)))
                        .count();
                    self.rects(&nodes[index..index + count]);
                    index += count;
                    continue;
                }
            }
            index += 1;
        }
    }

    fn rects(&mut self, nodes: &[&Node]) {
        let height = nodes
            .iter()
            .map(|node| match node {
                Node::Rect(_, lines) => lines.len(),
                _ => 1,
            })
            .max()
            .unwrap_or(0);
        let outer = self.prefix.len();
        let indent = self.column.saturating_sub(width(&self.prefix));
        self.prefix.push_str(&" ".repeat(indent));
        let mut is_first = true;
        for row in 0..height {
            let mut line = String::new();
            // Measured piece by piece: a wide table has thousands of them.
            let mut used = 0;
            let mut target = 0;
            for node in nodes {
                let missing = target - used.min(target);
                line.extend(std::iter::repeat_n(' ', missing));
                used += missing;
                let (piece, size) = match node {
                    Node::Rect(size, lines) => {
                        (lines.get(row).map_or("", String::as_str), Some(*size))
                    }
                    Node::Fill(text) => (text.as_str(), None),
                    _ => continue,
                };
                line.push_str(piece);
                let length = width(piece);
                used += length;
                target += size.unwrap_or(length);
            }
            // Rows with nothing in them leave no empty line.
            if line.is_empty() {
                continue;
            }
            if !is_first && self.newlines == 0 {
                self.newline();
            }
            is_first = false;
            self.text(&line);
        }
        self.prefix.truncate(outer);
    }

    fn text(&mut self, text: &str) {
        self.sized_text(width(text), text);
    }

    fn sized_text(&mut self, size: usize, text: &str) {
        if self.column == 0 && self.use_prefix && !self.prefix.is_empty() {
            self.output.push_str(&self.prefix);
            self.column += width(&self.prefix);
        }
        for number in &self.styles[self.styles_on..] {
            self.output.push_str(&styles::start(*number));
        }
        self.styles_on = self.styles.len();
        self.output.push_str(text);
        self.column += size;
        self.newlines = 0;
        self.line_has_text |= holds_line(text);
    }

    fn style(&mut self, number: Option<usize>) {
        if let Some(number) = number {
            self.styles.push(number);
            return;
        }
        self.styles.pop();
        while self.styles_on > self.styles.len() {
            self.output.push_str(styles::STYLE_END);
            self.styles_on -= 1;
        }
    }

    fn newline(&mut self) {
        for _ in 0..std::mem::take(&mut self.styles_on) {
            self.output.push_str(styles::STYLE_END);
        }
        if self.column == 0 && self.use_prefix {
            self.output.push_str(self.prefix.trim_end());
        }
        self.output.push('\n');
        self.column = 0;
        self.newlines += 1;
        self.line_has_text = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_do_not_contribute_to_text_width() {
        assert_eq!(width("\u{7}\u{8}\u{c}\r\t\u{b}"), 0);
        assert_eq!(width("a\r\t\u{b}日"), 3);
    }

    #[test]
    fn breaks_collapse_and_spaces_wrap() {
        let doc = cat![
            "one",
            space(),
            "two",
            space(),
            "three",
            cr(),
            blankline(),
            "x"
        ];
        assert_eq!(doc.render(Some(7)), "one two\nthree\n\nx");
        assert_eq!(doc.render(None), "one two three\n\nx");
    }

    #[test]
    fn leading_spaces_wrap_before_words_that_exceed_the_line() {
        assert_eq!(cat![space(), space(), "word"].render(Some(72)), "word");
        assert_eq!(
            cat![space(), "w".repeat(72)].render(Some(72)),
            format!("\n{}", "w".repeat(72))
        );
        assert_eq!(cat![space(), space(), "word"].render(None), "word");
    }

    #[test]
    fn control_characters_do_not_take_columns_when_wrapping() {
        let control = '\u{7}';
        let doc = cat!["x".repeat(67), control, space(), "word"];
        assert_eq!(
            doc.render(Some(72)),
            format!("{}\u{7} word", "x".repeat(67))
        );
        assert_eq!(width("a\u{9}\u{85}界"), width("a界"));
    }

    #[test]
    fn escapes_can_take_no_columns() {
        let mut doc = cat!["\"a\"", space(), "b", space(), "c"];
        doc.replace_keeping_width("\"", "\\\"");
        assert_eq!(doc.render(Some(5)), "\\\"a\\\" b\nc");
        assert_eq!(doc.offset(), 7);
    }

    #[test]
    fn prefixes_reach_wrapped_and_blank_lines() {
        let doc = prefixed("> ", cat!["one", space(), "two", blankline(), "three"]);
        assert_eq!(doc.render(Some(5)), "> one\n> two\n>\n> three");
    }

    #[test]
    fn many_rectangles_keep_their_columns() {
        let mut line = Doc::default();
        for column in 0..2000 {
            let contents = if column % 2 == 0 { "日\nbb" } else { "a" };
            let contents = join(contents.split('\n').map(text), &cr());
            line.push(rect(Justify::Left, 3, &contents));
            line.push(fill("|"));
        }
        let expected = format!("{}\n{}", "日 |a  |".repeat(1000), "bb |   |".repeat(1000));
        assert_eq!(line.render(None), expected);
    }

    #[test]
    fn a_part_laid_out_early_looks_the_same() {
        let part = || {
            let inner = cat![
                "a",
                space(),
                "b",
                cr(),
                nest(2, cat!["c", blankline(), "d"])
            ];
            cat!["<x>", cr(), nest(2, inner), cr(), "</x>"]
        };
        let around = |part: Doc| nest(3, cat!["-", part, space(), "e"]);
        let early = part().laid_out(false);
        assert!(matches!(early.nodes(), [Node::Lines(_)]));
        assert_eq!(
            around(early.clone()).render(None),
            around(part()).render(None)
        );
        assert_eq!(around(early.clone()).offset(), around(part()).offset());
        assert_eq!(early.min_offset(), 5);
        // Where lines wrap depends on what is before them.
        assert_eq!(part().laid_out(true), part());
        let flushed = cat!["a", flush("b"), "c"];
        assert_eq!(flushed.clone().laid_out(false), flushed);
    }

    #[test]
    fn rectangles_share_lines() {
        let doc = cat![
            rect(Justify::Left, 4, &"ab".into()),
            fill("|"),
            rect(Justify::Right, 3, &cat!["x", cr(), "yy"]),
        ];
        assert_eq!(doc.render(None), "ab  |  x\n    | yy");
    }

    #[test]
    fn wrapping_leaves_room_for_a_following_rectangle() {
        let doc = cat![
            "How",
            space(),
            "to",
            space(),
            "read",
            space(),
            "the",
            space(),
            "gauge.",
            rect(Justify::Center, 30, &"Tide gauge".into()),
        ];
        assert_eq!(
            doc.render(Some(30)),
            "How to read the\ngauge.          Tide gauge"
        );
    }

    #[test]
    fn the_whole_block_and_its_borders_count_before_a_line_breaks() {
        let doc = |end: &str| {
            cat![
                "a",
                space(),
                "b",
                fill("|"),
                rect(Justify::Left, 4, &"c".into()),
                fill("|"),
                end,
            ]
        };
        assert_eq!(doc("").render(Some(9)), "a b|c   |");
        assert_eq!(doc("").render(Some(8)), "a\nb|c   |");
        assert_eq!(doc("d").render(Some(9)), "a\nb|c   |d");
    }
}
