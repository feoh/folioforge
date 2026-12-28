//! Djot inline parsing.
//!
//! The reference library resolves delimiters left to right: an opener is
//! remembered until a matching closer arrives, and closing a container
//! turns every opener still open inside it into literal text. Emphasis-like
//! closers match the nearest opener of their kind anywhere in the stack; a
//! closer preceded by whitespace instead discards that opener (and all later
//! ones) before it is reconsidered as an opener. Quotes only close the
//! innermost open container. Attributes are attached once a run of inlines
//! is complete, so they see unmatched openers as the literal text they end
//! up as.
use super::ast::{Container, Inline, InlineKind, SourcePoint, SourcePos, SourceText, Target};
use super::attr::{self, Attr};
use super::is_space;
use crate::common::closing::MarkPlaces;
use std::collections::BTreeMap;

/// Containers allowed inside one another; later passes recurse once per level.
const MAX_DEPTH: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delim {
    Emph,
    Strong,
    Superscript,
    Subscript,
}

impl Delim {
    fn from_char(ch: char) -> Option<Self> {
        match ch {
            '_' => Some(Self::Emph),
            '*' => Some(Self::Strong),
            '^' => Some(Self::Superscript),
            '~' => Some(Self::Subscript),
            _ => None,
        }
    }

    fn char(self) -> char {
        match self {
            Self::Emph => '_',
            Self::Strong => '*',
            Self::Superscript => '^',
            Self::Subscript => '~',
        }
    }

    fn container(self) -> Container {
        match self {
            Self::Emph => Container::Emph,
            Self::Strong => Container::Strong,
            Self::Superscript => Container::Superscript,
            Self::Subscript => Container::Subscript,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenKind {
    Delim { delim: Delim, brace: bool },
    Highlight,
    Insert,
    Delete,
    DoubleQuote,
    SingleQuote,
    Bracket,
    ImageBracket,
}

impl OpenKind {
    fn literal(self) -> String {
        match self {
            Self::Delim { delim, brace } => {
                if brace {
                    format!("{{{}", delim.char())
                } else {
                    delim.char().to_string()
                }
            }
            Self::Highlight => "{=".to_owned(),
            Self::Insert => "{+".to_owned(),
            Self::Delete => "{-".to_owned(),
            Self::DoubleQuote => "\u{201c}".to_owned(),
            Self::SingleQuote => "\u{2019}".to_owned(),
            Self::Bracket => "[".to_owned(),
            Self::ImageBracket => "![".to_owned(),
        }
    }
}

enum Piece {
    Node(Inline),
    /// An opener and its position in the text.
    Opener(OpenKind, usize),
    Attr(Attr),
    /// The end of the scope that starts at the nearest `ScopeStart` before it.
    ScopeEnd(SourcePoint),
    /// An opener without a closer, as text. Every node up to its `ScopeEnd`
    /// has the source range of the whole scope.
    ScopeStart(Inline),
}

/// Places of the characters of joined source lines.
struct Places {
    /// The first character of each run of consecutive columns, and its place.
    runs: Vec<(usize, SourcePoint)>,
    len: usize,
    padding: u32,
}

impl Places {
    fn new(lines: &[SourceText], len: usize) -> Self {
        let mut runs = Vec::with_capacity(lines.len());
        let mut index = 0;
        for line in lines {
            runs.push((index, line.start));
            let mut column = line.start.column;
            for ch in line.text.chars() {
                index += 1;
                column = next_column(column, ch);
                if ch == '\t' {
                    let line = line.start.line;
                    runs.push((index, SourcePoint { line, column }));
                }
            }
            index += 1;
        }
        Self {
            runs,
            len,
            padding: lines.last().map_or(0, |line| line.padding),
        }
    }

    fn start(&self, index: usize) -> SourcePoint {
        let run = self.runs.partition_point(|(start, _)| *start <= index);
        let (start, mut point) = self.runs[run.saturating_sub(1)];
        point.column += (index - start) as u32;
        point
    }

    fn end(&self, index: usize) -> SourcePoint {
        let mut point = self.start(index);
        point.column -= 1;
        point
    }

    /// The end of a text node, which owns the padding after the last one.
    fn text_end(&self, index: usize) -> SourcePoint {
        let mut point = self.end(index);
        if index == self.len {
            point.column += self.padding;
        }
        point
    }
}

/// The column after `ch`; a tab stop is four columns wide.
pub(super) fn next_column(column: u32, ch: char) -> u32 {
    if ch == '\t' {
        column + 4 - (column - 1) % 4
    } else {
        column + 1
    }
}

struct Parser {
    chars: Vec<char>,
    marks: MarkPlaces,
    pos: usize,
    pieces: Vec<Piece>,
    /// Indices into `pieces` of openers still waiting for a closer.
    openers: Vec<usize>,
    /// Nesting depth of the containers in `pieces`, by index.
    depths: BTreeMap<usize, usize>,
    too_deep: bool,
    places: Option<Places>,
    /// Where the node that the current step adds starts.
    node_start: usize,
    /// The current step adds a node that the reference gives no source range.
    unplaced: bool,
    /// `pieces.len()` after a text was split into its last word and the rest.
    split_word: usize,
}

/// Parse the inline content of a paragraph, heading, caption or cell, given as
/// source lines.
pub(super) fn parse(lines: &[SourceText], source_positions: bool) -> Result<Vec<Inline>, String> {
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    let text = texts.join("\n");
    let places =
        (source_positions && !lines.is_empty()).then(|| Places::new(lines, text.chars().count()));
    let mut parser = Parser {
        places,
        node_start: 0,
        unplaced: false,
        split_word: 0,
        marks: MarkPlaces::default(),
        chars: text.chars().collect(),
        pos: 0,
        pieces: Vec::new(),
        openers: Vec::new(),
        depths: BTreeMap::new(),
        too_deep: false,
    };
    parser.run();
    if parser.too_deep {
        return Err(format!("inline nesting exceeds {MAX_DEPTH} levels"));
    }
    Ok(resolve(parser.pieces))
}

fn is_special(ch: char) -> bool {
    matches!(
        ch,
        '\\' | '\n'
            | '`'
            | '$'
            | '<'
            | ':'
            | '['
            | '!'
            | ']'
            | '{'
            | '_'
            | '*'
            | '^'
            | '~'
            | '='
            | '+'
            | '-'
            | '"'
            | '\''
            | '.'
    )
}

impl Parser {
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn prev(&self) -> Option<char> {
        self.pos.checked_sub(1).map(|index| self.chars[index])
    }

    fn push(&mut self, kind: InlineKind) {
        self.pieces.push(Piece::Node(Inline::new(kind)));
    }

    fn push_str(&mut self, text: &str) {
        self.push(InlineKind::Str(text.to_owned()));
    }

    fn open(&mut self, kind: OpenKind) {
        self.openers.push(self.pieces.len());
        self.pieces.push(Piece::Opener(kind, self.pos));
    }

    /// Position in `openers` of the nearest opener satisfying `test`.
    fn find_opener(&self, test: impl Fn(OpenKind) -> bool) -> Option<usize> {
        self.openers
            .iter()
            .rposition(|&index| match self.pieces[index] {
                Piece::Opener(kind, _) => test(kind),
                _ => false,
            })
    }

    fn top_opener(&self) -> Option<OpenKind> {
        self.openers
            .last()
            .and_then(|&index| match self.pieces[index] {
                Piece::Opener(kind, _) => Some(kind),
                _ => None,
            })
    }

    /// An emphasis-like opener directly followed by attributes is literal
    /// text that the attributes then apply to.
    fn attributes_at(&self, index: usize) -> bool {
        self.chars.get(index) == Some(&'{')
            && matches!(attr::scan(&self.chars, index), attr::Scan::Done(..))
    }

    /// Whether `openers[slot]` is not the first of a run such as `**`.
    fn continues_run(&self, slot: usize) -> bool {
        let index = self.openers[slot];
        slot > 0
            && self.openers[slot - 1] + 1 == index
            && match (&self.pieces[index - 1], &self.pieces[index]) {
                (
                    Piece::Opener(first @ OpenKind::Delim { brace: false, .. }, _),
                    Piece::Opener(second, _),
                ) => first == second,
                _ => false,
            }
    }

    /// Turn the last opener, which has no content yet, into text, together
    /// with the run that it ends.
    fn kill_empty(&mut self, kind: OpenKind) {
        if self.top_opener() != Some(kind) || !self.is_empty_content(self.openers.len() - 1) {
            return;
        }
        self.kill_from(self.run_start(self.openers.len() - 1), self.here());
    }

    fn run_start(&self, mut slot: usize) -> usize {
        while self.continues_run(slot) {
            slot -= 1;
        }
        slot
    }

    fn is_empty_content(&self, slot: usize) -> bool {
        self.openers[slot] + 1 == self.pieces.len()
    }

    /// Turn the opener at `openers[slot]` and every later one into text. The
    /// scope of the first one stops at `end`.
    fn kill_from(&mut self, slot: usize, end: Option<SourcePoint>) {
        let mut scope = end;
        for &index in self.openers.get(slot..).unwrap_or_default() {
            if let Piece::Opener(kind, start) = self.pieces[index] {
                let mut node = Inline::new(InlineKind::Str(kind.literal()));
                node.source_pos = self.places.as_ref().map(|places| {
                    let length = 1 + usize::from(matches!(self.chars[start], '{' | '!'));
                    SourcePos {
                        start: places.start(start),
                        end: places.text_end(start + length),
                    }
                });
                self.pieces[index] = match scope.take() {
                    Some(end) => {
                        self.pieces.push(Piece::ScopeEnd(end));
                        Piece::ScopeStart(node)
                    }
                    None => Piece::Node(node),
                };
            }
        }
        self.openers.truncate(slot);
    }

    /// The place before the current character.
    fn here(&self) -> Option<SourcePoint> {
        self.places.as_ref().map(|places| places.end(self.pos))
    }

    fn span(&self, start: usize, end: usize) -> Option<SourcePos> {
        self.places.as_ref().map(|places| SourcePos {
            start: places.start(start),
            end: places.end(end),
        })
    }

    /// Give the nodes that the current step added their source range.
    fn place_nodes(&mut self) {
        let unplaced = std::mem::take(&mut self.unplaced);
        let Some(places) = self.places.as_ref().filter(|_| !unplaced) else {
            return;
        };
        if let Some(Piece::Node(node)) = self.pieces.last_mut() {
            if node.source_pos.is_none() {
                node.source_pos = Some(SourcePos {
                    start: places.start(self.node_start),
                    end: match node.kind {
                        InlineKind::Str(_) => places.text_end(self.pos),
                        _ => places.end(self.pos),
                    },
                });
            }
        }
    }

    /// Close the opener at `openers[slot]`, returning its resolved content.
    fn close(&mut self, slot: usize) -> Vec<Inline> {
        let index = self.openers[slot];
        if let Piece::Opener(_, start) = self.pieces[index] {
            self.node_start = start;
        }
        self.kill_from(slot + 1, self.here());
        self.openers.truncate(slot);
        let content: Vec<Piece> = self.pieces.drain(index + 1..).collect();
        self.pieces.truncate(index);
        let inner = self.depths.split_off(&index);
        let depth = 1 + inner.into_values().max().unwrap_or(0);
        self.too_deep |= depth > MAX_DEPTH;
        self.depths.insert(index, depth);
        resolve(content)
    }

    fn close_container(&mut self, slot: usize, container: Container) {
        self.unplaced = self.continues_run(slot);
        let content = self.close(slot);
        self.push(InlineKind::Nested(container, content));
    }

    fn run(&mut self) {
        while let Some(ch) = self.peek(0).filter(|_| !self.too_deep) {
            self.node_start = self.pos;
            match ch {
                '\\' => self.escape(),
                '\n' => {
                    self.push(InlineKind::SoftBreak);
                    self.pos += 1;
                }
                '`' => self.verbatim(None),
                '$' => self.dollar(),
                '<' => self.autolink(),
                ':' => self.symbol(),
                '[' => self.open_bracket(),
                '!' if self.peek(1) == Some('[') => {
                    self.open(OpenKind::ImageBracket);
                    self.pos += 2;
                }
                ']' => self.close_bracket(),
                '{' => self.brace(),
                '_' | '*' | '^' | '~' => self.delimiter(ch),
                '=' | '+' if self.peek(1) == Some('}') => self.edit_closer(ch),
                '-' => self.hyphens(),
                '"' => self.double_quote(),
                '\'' => self.single_quote(),
                '.' if self.peek(1) == Some('.') && self.peek(2) == Some('.') => {
                    self.push_str("\u{2026}");
                    self.pos += 3;
                }
                _ => self.text(),
            }
            self.place_nodes();
        }
        let end = self.places.as_ref();
        let end = end.map(|places| places.text_end(self.pos));
        self.kill_from(0, end);
    }

    fn text(&mut self) {
        let start = self.pos;
        self.pos += 1;
        while self.peek(0).is_some_and(|ch| !is_special(ch)) {
            self.pos += 1;
        }
        let mut word = start;
        if self.places.is_some() {
            // Attributes apply to the last word, so it is a node of its own.
            word = (start..self.pos)
                .rfind(|&index| self.chars[index] == ' ')
                .map_or(start, |space| space + 1);
        }
        if word > start && word < self.pos {
            let mut node = Inline::new(InlineKind::Str(self.chars[start..word].iter().collect()));
            node.source_pos = self.span(start, word);
            self.pieces.push(Piece::Node(node));
            self.split_word = self.pieces.len() + 1;
            self.node_start = word;
        } else {
            word = start;
        }
        self.push(InlineKind::Str(self.chars[word..self.pos].iter().collect()));
    }

    /// The reference counts one column too many for the text before a word
    /// that attributes follow directly.
    fn shift_split_word(&mut self) {
        let word = self.pieces.len();
        if self.places.is_none() || word < 2 || self.split_word != word {
            return;
        }
        self.split_word = 0;
        if let [Piece::Node(front), Piece::Node(word)] = &mut self.pieces[word - 2..] {
            if let (Some(front), Some(word)) = (&mut front.source_pos, &mut word.source_pos) {
                front.end.column += 1;
                word.start.column += 1;
            }
        }
    }

    fn escape(&mut self) {
        let mut spaces = 1;
        while self.peek(spaces) == Some(' ') {
            spaces += 1;
        }
        if spaces > 1 && self.peek(spaces) == Some('\n') {
            self.trim_before_break();
            self.push(InlineKind::HardBreak);
            self.pos += spaces + 1;
            return;
        }
        match self.peek(1) {
            Some('\n') => {
                self.trim_before_break();
                self.push(InlineKind::HardBreak);
                self.pos += 2;
            }
            Some(' ') => {
                self.push(InlineKind::NonBreakingSpace);
                self.pos += 2;
            }
            Some(ch) if ch.is_ascii_punctuation() => {
                self.push(InlineKind::Str(ch.to_string()));
                self.pos += 2;
            }
            _ => {
                self.push_str("\\");
                self.pos += 1;
            }
        }
    }

    /// A line break absorbs the spaces before it. Without source ranges that
    /// happens when the inlines are joined.
    fn trim_before_break(&mut self) {
        if self.places.is_none() {
            return;
        }
        if let Some(Piece::Node(Inline {
            kind: InlineKind::Str(text),
            ..
        })) = self.pieces.last_mut()
        {
            text.truncate(text.trim_end_matches(' ').len());
            if text.is_empty() {
                self.pieces.pop();
            }
        }
    }

    /// `` ` ``-delimited verbatim, optionally as math or a raw inline.
    fn verbatim(&mut self, math: Option<bool>) {
        let start = self.pos;
        let mut run = 0;
        while self.peek(run) == Some('`') {
            run += 1;
        }
        let content_start = start + run;
        let mut index = content_start;
        let mut content_end = self.chars.len();
        let mut after = self.chars.len();
        while index < self.chars.len() {
            if self.chars[index] == '`' {
                let mut length = 0;
                while self.chars.get(index + length) == Some(&'`') {
                    length += 1;
                }
                if length == run {
                    content_end = index;
                    after = index + length;
                    break;
                }
                index += length;
            } else {
                index += 1;
            }
        }
        let mut content = &self.chars[content_start..content_end];
        if content.len() >= 2 && content[0] == ' ' && content[1] == '`' {
            content = &content[1..];
        }
        if content.len() >= 2
            && content[content.len() - 1] == ' '
            && content[content.len() - 2] == '`'
        {
            content = &content[..content.len() - 1];
        }
        let text: String = content.iter().collect();
        self.pos = after;
        if let Some(display) = math {
            self.push(InlineKind::Math { display, text });
            return;
        }
        if content_end < self.chars.len() && self.peek(0) == Some('{') && self.peek(1) == Some('=')
        {
            let mut end = self.pos + 2;
            while end < self.chars.len() && self.chars[end] != '}' && !is_space(self.chars[end]) {
                end += 1;
            }
            if end > self.pos + 2 && self.chars.get(end) == Some(&'}') {
                let format: String = self.chars[self.pos + 2..end].iter().collect();
                self.pos = end + 1;
                self.push(InlineKind::RawInline { format, text });
                return;
            }
        }
        self.push(InlineKind::Verbatim(text));
    }

    fn dollar(&mut self) {
        if self.peek(1) == Some('`') {
            self.pos += 1;
            self.verbatim(Some(false));
        } else if self.peek(1) == Some('$') && self.peek(2) == Some('`') {
            self.pos += 2;
            self.verbatim(Some(true));
        } else {
            self.push_str("$");
            self.pos += 1;
        }
    }

    fn autolink(&mut self) {
        let start = self.pos + 1;
        let mut end = start;
        while end < self.chars.len() && !matches!(self.chars[end], '>' | '<' | '\n') {
            end += 1;
        }
        if end > start && self.chars.get(end) == Some(&'>') {
            let content: String = self.chars[start..end].iter().collect();
            let kind = match content.find(['@', ':']) {
                Some(index) if content[index..].starts_with('@') && index > 0 => {
                    Some(InlineKind::EmailLink(content))
                }
                Some(index) if content[index..].starts_with(':') => {
                    Some(InlineKind::UrlLink(content))
                }
                _ if content.contains(" src=") => Some(InlineKind::UrlLink(content)),
                _ if content.starts_with("?xml ") => Some(InlineKind::UrlLink(content)),
                _ => None,
            };
            if let Some(kind) = kind {
                self.push(kind);
                self.pos = end + 1;
                return;
            }
        }
        self.push_str("<");
        self.pos += 1;
    }

    fn symbol(&mut self) {
        let start = self.pos + 1;
        let mut end = start;
        while end < self.chars.len()
            && (self.chars[end].is_ascii_alphanumeric()
                || matches!(self.chars[end], '_' | '+' | '-'))
        {
            end += 1;
        }
        if end > start && self.chars.get(end) == Some(&':') {
            let name: String = self.chars[start..end].iter().collect();
            self.push(InlineKind::Symbol(name));
            self.pos = end + 1;
        } else {
            self.push_str(":");
            self.pos += 1;
        }
    }

    fn open_bracket(&mut self) {
        if self.peek(1) == Some('^') {
            let start = self.pos + 2;
            let mut end = start;
            while end < self.chars.len() && !matches!(self.chars[end], ']' | '\n') {
                end += 1;
            }
            if self.chars.get(end) == Some(&']') {
                let label: String = self.chars[start..end].iter().collect();
                self.push(InlineKind::FootnoteReference(label));
                self.pos = end + 1;
                return;
            }
        }
        self.open(OpenKind::Bracket);
        self.pos += 1;
    }

    fn close_bracket(&mut self) {
        let Some(slot) =
            self.find_opener(|kind| matches!(kind, OpenKind::Bracket | OpenKind::ImageBracket))
        else {
            self.push_str("]");
            self.pos += 1;
            return;
        };
        let image = matches!(
            self.pieces[self.openers[slot]],
            Piece::Opener(OpenKind::ImageBracket, _)
        );
        let after = self.pos + 1;
        match self.chars.get(after) {
            Some('(') => {
                if let Some((url, end)) = self.scan_destination(after + 1) {
                    let content = self.close(slot);
                    let target = Target::Direct(url);
                    self.push(if image {
                        InlineKind::Image(content, target)
                    } else {
                        InlineKind::Link(content, target)
                    });
                    self.pos = end;
                    return;
                }
            }
            Some('[') => {
                let start = after + 1;
                let mut end = start;
                while end < self.chars.len() && !matches!(self.chars[end], ']' | '[') {
                    end += 1;
                }
                if self.chars.get(end) == Some(&']') {
                    let raw: String = self.chars[start..end].iter().collect();
                    let content = self.close(slot);
                    let label = if raw.is_empty() {
                        plain_text(&content)
                    } else {
                        raw
                    };
                    let target = Target::Reference(normalize_label(&label));
                    self.push(if image {
                        InlineKind::Image(content, target)
                    } else {
                        InlineKind::Link(content, target)
                    });
                    self.pos = end + 1;
                    return;
                }
            }
            Some('{') if !image => {
                let content = self.close(slot);
                self.push(InlineKind::Nested(Container::Span, content));
                self.pos = after;
                return;
            }
            _ => {}
        }
        self.push_str("]");
        self.pos += 1;
        self.place_nodes();
        self.kill_from(slot, self.here());
    }

    /// A link destination after `(`: newlines are dropped, backslash escapes
    /// punctuation and parentheses nest.
    fn scan_destination(&self, start: usize) -> Option<(String, usize)> {
        self.marks.next(&self.chars, ")", start)?;
        let mut url = String::new();
        let mut depth = 0usize;
        let mut index = start;
        while let Some(&ch) = self.chars.get(index) {
            match ch {
                '\\' if self
                    .chars
                    .get(index + 1)
                    .is_some_and(|next| next.is_ascii_punctuation()) =>
                {
                    url.push(self.chars[index + 1]);
                    index += 2;
                    continue;
                }
                '\n' => {}
                '(' => {
                    depth += 1;
                    url.push(ch);
                }
                ')' => {
                    if depth == 0 {
                        return Some((url, index + 1));
                    }
                    depth -= 1;
                    url.push(ch);
                }
                _ => url.push(ch),
            }
            index += 1;
        }
        None
    }

    fn brace(&mut self) {
        let next = self.peek(1);
        let has_after = self.pos + 2 < self.chars.len();
        let kind = match next {
            Some('"') => Some(OpenKind::DoubleQuote),
            Some('\'') => Some(OpenKind::SingleQuote),
            Some(ch) if has_after => match ch {
                '_' | '*' | '^' | '~' => {
                    Delim::from_char(ch).map(|delim| OpenKind::Delim { delim, brace: true })
                }
                '=' => Some(OpenKind::Highlight),
                '+' => Some(OpenKind::Insert),
                '-' => Some(OpenKind::Delete),
                _ => None,
            },
            _ => None,
        };
        if let Some(kind) = kind {
            let quote = matches!(kind, OpenKind::DoubleQuote | OpenKind::SingleQuote);
            let empty = self.peek(2) == Some('}');
            // In `{X}` the brace is text and `X}` a closer. The brace is also
            // text where `X` alone closes and cannot open.
            let closes = match kind {
                OpenKind::Delim { delim, .. } => {
                    let bare = OpenKind::Delim {
                        delim,
                        brace: false,
                    };
                    self.find_opener(|open| open == bare).is_some()
                        && (self.peek(2) == Some(delim.char()) || self.attributes_at(self.pos + 2))
                }
                _ => false,
            };
            if closes || empty && (!quote || self.find_opener(|open| open == kind).is_some()) {
                self.push_str("{");
                self.pos += 1;
                return;
            }
            if quote || !self.attributes_at(self.pos + 2) {
                self.open(kind);
                // `{"}` opens a quote too.
                self.pos += usize::from(empty);
            } else {
                self.push(InlineKind::Str(kind.literal()));
            }
            self.pos += 2;
            return;
        }
        if let attr::Scan::Done(attr, end) = attr::scan(&self.chars, self.pos) {
            // Attributes right after an opener have nothing to attach to.
            if !matches!(self.pieces.last(), Some(Piece::Opener(..))) {
                self.shift_split_word();
                self.pieces.push(Piece::Attr(attr));
            }
            self.pos = end;
            return;
        }
        self.push_str("{");
        self.pos += 1;
    }

    fn delimiter(&mut self, ch: char) {
        let Some(delim) = Delim::from_char(ch) else {
            return;
        };
        if self.peek(1) == Some('}') {
            if let Some(slot) = self
                .find_opener(|kind| kind == OpenKind::Delim { delim, brace: true })
                .filter(|&slot| !self.is_empty_content(slot))
            {
                self.close_container(slot, delim.container());
                self.pos += 2;
                return;
            }
            self.kill_empty(OpenKind::Delim { delim, brace: true });
            if let Some(slot) = self.find_opener(|kind| {
                kind == OpenKind::Delim {
                    delim,
                    brace: false,
                }
            }) {
                self.kill_from(self.run_start(slot), self.here());
            }
        } else if let Some(slot) = self.find_opener(|kind| {
            kind == OpenKind::Delim {
                delim,
                brace: false,
            }
        }) {
            if self.prev().is_some_and(is_space) {
                self.kill_from(self.run_start(slot), self.here());
            } else if !self.is_empty_content(slot) {
                self.close_container(slot, delim.container());
                self.pos += 1;
                return;
            }
        }
        if self
            .peek(1)
            .is_some_and(|next| !is_space(next) && next != '}')
            && !self.attributes_at(self.pos + 1)
        {
            self.open(OpenKind::Delim {
                delim,
                brace: false,
            });
        } else {
            self.kill_empty(OpenKind::Delim {
                delim,
                brace: false,
            });
            self.push(InlineKind::Str(ch.to_string()));
        }
        self.pos += 1;
    }

    fn edit_closer(&mut self, ch: char) {
        let (wanted, container) = if ch == '=' {
            (OpenKind::Highlight, Container::Highlight)
        } else {
            (OpenKind::Insert, Container::Insert)
        };
        if let Some(slot) = self
            .find_opener(|kind| kind == wanted)
            .filter(|&slot| !self.is_empty_content(slot))
        {
            self.close_container(slot, container);
            self.pos += 2;
        } else {
            self.kill_empty(wanted);
            self.push(InlineKind::Str(ch.to_string()));
            self.pos += 1;
        }
    }

    fn hyphens(&mut self) {
        let delete_open = self
            .find_opener(|kind| kind == OpenKind::Delete)
            .filter(|&slot| !self.is_empty_content(slot));
        if self.peek(1) == Some('}') {
            if let Some(slot) = delete_open {
                self.close_container(slot, Container::Delete);
                self.pos += 2;
                return;
            }
            self.kill_empty(OpenKind::Delete);
        }
        let mut run = 0;
        while self.peek(run) == Some('-') {
            run += 1;
        }
        if self.peek(run) == Some('}') {
            run -= 1;
        }
        if run == 0 {
            self.push_str("-");
            self.pos += 1;
            return;
        }
        let text = if run == 1 {
            "-".to_owned()
        } else {
            let (em, en) = if run % 3 == 0 {
                (run / 3, 0)
            } else if run % 2 == 0 {
                (0, run / 2)
            } else if run % 3 == 2 {
                (run / 3, 1)
            } else {
                (run / 3 - 1, 2)
            };
            "\u{2014}".repeat(em) + &"\u{2013}".repeat(en)
        };
        self.push(InlineKind::Str(text));
        self.pos += run;
    }

    fn double_quote(&mut self) {
        let top_is_quote = self.top_opener() == Some(OpenKind::DoubleQuote);
        if self.peek(1) == Some('}') {
            if top_is_quote {
                let slot = self.openers.len() - 1;
                self.close_container(slot, Container::DoubleQuoted);
                self.pos += 2;
            } else {
                self.push_str("\u{201d}");
                self.pos += 1;
            }
            return;
        }
        // A quote mark that cannot open closes even after a space.
        let can_close =
            self.prev().is_some_and(|prev| !is_space(prev)) || self.peek(1).is_some_and(is_space);
        if can_close && top_is_quote {
            let slot = self.openers.len() - 1;
            self.close_container(slot, Container::DoubleQuoted);
        } else {
            self.open(OpenKind::DoubleQuote);
        }
        self.pos += 1;
    }

    fn single_quote(&mut self) {
        let top_is_quote = self.top_opener() == Some(OpenKind::SingleQuote);
        if self.peek(1) == Some('}') {
            if top_is_quote {
                let slot = self.openers.len() - 1;
                self.close_container(slot, Container::SingleQuoted);
            } else {
                self.push_str("\u{2019}");
            }
            self.pos += 2;
            return;
        }
        let prev = self.prev();
        let next = self.peek(1);
        let can_close =
            prev.is_some_and(|prev| !is_space(prev)) && !next.is_some_and(char::is_alphanumeric);
        if can_close && top_is_quote {
            let slot = self.openers.len() - 1;
            self.close_container(slot, Container::SingleQuoted);
        } else if prev
            .is_none_or(|prev| is_space(prev) || matches!(prev, '"' | '\'' | '(' | '[' | '{'))
        {
            self.open(OpenKind::SingleQuote);
        } else {
            self.push_str("\u{2019}");
        }
        self.pos += 1;
    }
}

/// Turn parsed pieces into inlines: unmatched openers become text, adjacent
/// text merges, and attributes attach to the node before them (to the last
/// word of a text node).
fn resolve(mut pieces: Vec<Piece>) -> Vec<Inline> {
    place_scopes(&mut pieces);
    let mut out: Vec<Inline> = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Node(node) | Piece::ScopeStart(node) => push_merged(&mut out, node),
            Piece::Opener(kind, _) => {
                push_merged(&mut out, Inline::new(InlineKind::Str(kind.literal())))
            }
            Piece::ScopeEnd(_) => {}
            Piece::Attr(attr) => {
                if attr.is_empty() {
                    continue;
                }
                let Some(last) = out.pop() else {
                    continue;
                };
                match last.kind {
                    InlineKind::Str(ref text) if last.attr.is_empty() && text.contains(' ') => {
                        let split = text.rfind(' ').map_or(0, |index| index + 1);
                        let (front, word) = text.split_at(split);
                        let (front, word) = (front.to_owned(), word.to_owned());
                        out.push(Inline {
                            source_pos: last.source_pos,
                            ..Inline::new(InlineKind::Str(front))
                        });
                        if !word.is_empty() {
                            out.push(Inline {
                                attr,
                                source_pos: last.source_pos,
                                kind: InlineKind::Str(word),
                            });
                        }
                    }
                    _ => {
                        let mut last = last;
                        last.attr.merge(&attr);
                        out.push(last);
                    }
                }
                merge_equal_attr_text(&mut out);
            }
        }
    }
    if out.iter().any(|node| node.source_pos.is_some()) {
        let words = std::mem::take(&mut out);
        for word in words {
            out.push(word);
            merge_equal_attr_text(&mut out);
        }
    }
    out
}

/// Give every node in the scope of an unmatched opener the range of that
/// scope. A scope that holds only text is one text node, which needs no help.
fn place_scopes(pieces: &mut [Piece]) {
    // For each open scope from the outside in: its end, and whether it holds
    // more than text.
    let mut ends: Vec<(usize, SourcePoint)> = Vec::new();
    let mut last_other = None;
    // The outermost scopes with more than text in them, last one first.
    let mut scopes: Vec<(usize, usize, SourcePoint)> = Vec::new();
    for (index, piece) in pieces.iter().enumerate().rev() {
        match piece {
            Piece::ScopeEnd(point) => ends.push((index, *point)),
            Piece::ScopeStart(_) => {
                if let Some((end, point)) = ends.pop() {
                    if ends.is_empty() && last_other.is_some_and(|other| other < end) {
                        scopes.push((index, end, point));
                    }
                }
            }
            Piece::Node(Inline {
                kind: InlineKind::Str(_),
                ..
            })
            | Piece::Opener(..) => {}
            Piece::Node(_) | Piece::Attr(_) => last_other = Some(index),
        }
    }
    for (start, end, point) in scopes {
        let Piece::ScopeStart(Inline {
            source_pos: Some(first),
            ..
        }) = &pieces[start]
        else {
            continue;
        };
        let scope = SourcePos {
            start: first.start,
            end: point,
        };
        for piece in &mut pieces[start..end] {
            if let Piece::Node(node) | Piece::ScopeStart(node) = piece {
                let range = node.source_pos.unwrap_or(scope);
                node.source_pos = Some(scope.union(range));
            }
        }
    }
}

/// Join the range of a node to the range of the text before it.
fn extend_source_pos(previous: &mut Inline, last: Option<SourcePos>) {
    if let (Some(range), Some(last)) = (&mut previous.source_pos, last) {
        *range = range.union(last);
    }
}

/// Adjacent text nodes carrying identical attributes are one node.
fn merge_equal_attr_text(out: &mut Vec<Inline>) {
    let [.., previous, last] = out.as_slice() else {
        return;
    };
    if previous.attr != last.attr {
        return;
    }
    if let (InlineKind::Str(_), InlineKind::Str(text)) = (&previous.kind, &last.kind) {
        let (text, source_pos) = (text.clone(), last.source_pos);
        out.pop();
        if let Some(previous) = out.last_mut() {
            extend_source_pos(previous, source_pos);
            if let InlineKind::Str(existing) = &mut previous.kind {
                existing.push_str(&text);
            }
        }
    }
}

fn push_merged(out: &mut Vec<Inline>, node: Inline) {
    if let (Some(last), InlineKind::Str(text)) = (out.last_mut(), &node.kind) {
        if node.attr.is_empty() && last.attr.is_empty() {
            if let InlineKind::Str(existing) = &mut last.kind {
                // The last word keeps a source range of its own until
                // attributes have had their chance to apply to it.
                if node.source_pos.is_some() && existing.ends_with(' ') && !text.ends_with(' ') {
                    out.push(node);
                    return;
                }
                existing.push_str(text);
                extend_source_pos(last, node.source_pos);
                return;
            }
        }
    }
    out.push(node);
}

/// Reference labels match after collapsing each run of whitespace to one
/// space (leading and trailing whitespace is kept).
pub(super) fn normalize_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut in_space = false;
    for ch in label.chars() {
        if is_space(ch) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    out
}

/// The text of inlines as the reference uses it for heading identifiers and
/// implicit reference labels.
pub(super) fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    collect_text(inlines, &mut out);
    out
}

fn collect_text(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match &inline.kind {
            InlineKind::Str(text)
            | InlineKind::Verbatim(text)
            | InlineKind::Math { text, .. }
            | InlineKind::UrlLink(text)
            | InlineKind::EmailLink(text) => out.push_str(text),
            InlineKind::FootnoteReference(label) => {
                out.push_str("[^");
                out.push_str(label);
                out.push(']');
            }
            InlineKind::SoftBreak | InlineKind::HardBreak => out.push('\n'),
            InlineKind::NonBreakingSpace => out.push(' '),
            InlineKind::RawInline { .. } => {}
            InlineKind::Symbol(name) => {
                out.push(':');
                out.push_str(name);
                out.push(':');
            }
            InlineKind::Nested(Container::DoubleQuoted, children) => {
                out.push('\u{201c}');
                collect_text(children, out);
                out.push('\u{201d}');
            }
            InlineKind::Nested(Container::SingleQuoted, children) => {
                out.push('\u{2018}');
                collect_text(children, out);
                out.push('\u{2019}');
            }
            InlineKind::Nested(_, children)
            | InlineKind::Link(children, _)
            | InlineKind::Image(children, _) => collect_text(children, out),
        }
    }
}
