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
use super::ast::{Container, Inline, InlineKind, Target};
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
    Opener(OpenKind),
    Attr(Attr),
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
}

/// Parse the inline content of a paragraph, heading, caption or cell.
pub(super) fn parse(text: &str) -> Result<Vec<Inline>, String> {
    let mut parser = Parser {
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
        self.pieces.push(Piece::Opener(kind));
    }

    /// Position in `openers` of the nearest opener satisfying `test`.
    fn find_opener(&self, test: impl Fn(OpenKind) -> bool) -> Option<usize> {
        self.openers
            .iter()
            .rposition(|&index| match self.pieces[index] {
                Piece::Opener(kind) => test(kind),
                _ => false,
            })
    }

    fn top_opener(&self) -> Option<OpenKind> {
        self.openers
            .last()
            .and_then(|&index| match self.pieces[index] {
                Piece::Opener(kind) => Some(kind),
                _ => None,
            })
    }

    /// An emphasis-like opener directly followed by attributes is literal
    /// text that the attributes then apply to.
    fn attributes_at(&self, index: usize) -> bool {
        self.chars.get(index) == Some(&'{')
            && matches!(attr::scan(&self.chars, index), attr::Scan::Done(..))
    }

    fn is_empty_content(&self, slot: usize) -> bool {
        self.openers[slot] + 1 == self.pieces.len()
    }

    /// Turn the opener at `openers[slot]` and every later one into text.
    fn kill_from(&mut self, slot: usize) {
        for &index in &self.openers[slot..] {
            if let Piece::Opener(kind) = self.pieces[index] {
                self.pieces[index] = Piece::Node(Inline::new(InlineKind::Str(kind.literal())));
            }
        }
        self.openers.truncate(slot);
    }

    /// Close the opener at `openers[slot]`, returning its resolved content.
    fn close(&mut self, slot: usize) -> Vec<Inline> {
        let index = self.openers[slot];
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
        let content = self.close(slot);
        self.push(InlineKind::Nested(container, content));
    }

    fn run(&mut self) {
        while let Some(ch) = self.peek(0).filter(|_| !self.too_deep) {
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
        }
    }

    fn text(&mut self) {
        let start = self.pos;
        self.pos += 1;
        while self.peek(0).is_some_and(|ch| !is_special(ch)) {
            self.pos += 1;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        self.push(InlineKind::Str(text));
    }

    fn escape(&mut self) {
        let mut spaces = 1;
        while self.peek(spaces) == Some(' ') {
            spaces += 1;
        }
        if spaces > 1 && self.peek(spaces) == Some('\n') {
            self.push(InlineKind::HardBreak);
            self.pos += spaces + 1;
            return;
        }
        match self.peek(1) {
            Some('\n') => {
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
            Piece::Opener(OpenKind::ImageBracket)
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
        self.kill_from(slot);
        self.push_str("]");
        self.pos += 1;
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
            // `{X}` where `X}` closes an open `{X`: the brace is text.
            if self.peek(2) == Some('}')
                && self
                    .find_opener(|open| open == kind)
                    .is_some_and(|slot| !self.is_empty_content(slot))
            {
                self.push_str("{");
                self.pos += 1;
                return;
            }
            let quote = matches!(kind, OpenKind::DoubleQuote | OpenKind::SingleQuote);
            if quote || !self.attributes_at(self.pos + 2) {
                self.open(kind);
            } else {
                self.push(InlineKind::Str(kind.literal()));
            }
            self.pos += 2;
            return;
        }
        if let attr::Scan::Done(attr, end) = attr::scan(&self.chars, self.pos) {
            // Attributes right after an opener have nothing to attach to.
            if !matches!(self.pieces.last(), Some(Piece::Opener(_))) {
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
            if let Some(slot) = self.find_opener(|kind| {
                kind == OpenKind::Delim {
                    delim,
                    brace: false,
                }
            }) {
                self.kill_from(slot);
            }
        } else if let Some(slot) = self.find_opener(|kind| {
            kind == OpenKind::Delim {
                delim,
                brace: false,
            }
        }) {
            if self.prev().is_some_and(is_space) {
                self.kill_from(slot);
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
        let can_close = self.prev().is_some_and(|prev| !is_space(prev));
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
fn resolve(pieces: Vec<Piece>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Node(node) => push_merged(&mut out, node),
            Piece::Opener(kind) => {
                push_merged(&mut out, Inline::new(InlineKind::Str(kind.literal())))
            }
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
                        out.push(Inline::new(InlineKind::Str(front)));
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
    out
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
        let text = text.clone();
        out.pop();
        if let Some(Inline {
            kind: InlineKind::Str(existing),
            ..
        }) = out.last_mut()
        {
            existing.push_str(&text);
        }
    }
}

fn push_merged(out: &mut Vec<Inline>, node: Inline) {
    if let (Some(last), InlineKind::Str(text)) = (out.last_mut(), &node.kind) {
        if node.attr.is_empty() && last.attr.is_empty() {
            if let InlineKind::Str(existing) = &mut last.kind {
                existing.push_str(text);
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
