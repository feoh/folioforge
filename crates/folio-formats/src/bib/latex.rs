//! The LaTeX subset found in bibliography fields, read into inlines the way
//! the reference reads a field (its LaTeX reader with `raw_tex` and `smart`).
//!
//! Supported: words, spaces, soft breaks and blank-line paragraphs, `%`
//! comments, brace groups (a non-empty group becomes an unattributed `Span`,
//! which later marks case protection), `~`, `--`/`---`, ``` `` ''``` and
//! `` ` '`` quotes, apostrophes, `$…$`/`$$…$$`/`\(…\)`/`\[…\]` math, escaped
//! specials, `\,`, `\ `, `\\`, `\newline`, `\par`, accent commands (composed
//! with [`compose`](super::compose)), special letters and symbols (`\ss`,
//! `\o`, `\i`, `\S`, …), common font commands and declarations, case
//! commands, `\url`, `\href` and `\nolinkurl`, citation commands, notes,
//! `\enquote`, colors, `\foreignlanguage` and verbatim text. Any other command, with its
//! bracket and brace arguments, becomes a `latex` `RawInline`. Unclosed math
//! or groups, a stray `}` and `#1` parameters make the field unparseable.

mod citations;
mod languages;

use super::compose::compose;
use folio_core::model::{Attr, Block, Inline, MathType, QuoteType, Target};

const NBSP: &str = "\u{a0}";

/// Read a field into paragraphs of inlines. Paragraphs are trimmed, empty
/// ones are dropped, and soft breaks become spaces. `None` means the field
/// does not parse (unclosed math), and the reference then ignores it.
pub(super) fn paragraphs(text: &str) -> Option<Vec<Vec<Inline>>> {
    let chars: Vec<char> = text.chars().collect();
    let mut parser = Parser {
        chars: &chars,
        pos: 0,
        depth: 0,
        quotes: 0,
        missing_close: Vec::new(),
        failed: false,
    };
    let mut paragraphs = Vec::new();
    let mut current = Inlines::default();
    loop {
        let stop = parser.inlines(&mut current, Context::Top);
        let mut inlines = current.0;
        current = Inlines::default();
        soft_breaks_to_spaces(&mut inlines);
        let inlines = trim(inlines);
        if !inlines.is_empty() {
            paragraphs.push(inlines);
        }
        if parser.failed {
            return None;
        }
        if stop == Stop::End {
            return Some(paragraphs);
        }
    }
}

/// Plain text of inlines, as the reference's `stringify` computes it.
pub(super) fn stringify(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        push_text(inline, &mut text);
    }
    text
}

fn push_text(inline: &Inline, text: &mut String) {
    match inline {
        Inline::Str(value) | Inline::Code(_, value) | Inline::Math(_, value) => {
            text.push_str(value)
        }
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => text.push(' '),
        Inline::Quoted(kind, children) => {
            let (open, close) = match kind {
                QuoteType::SingleQuote => ('‘', '’'),
                QuoteType::DoubleQuote => ('“', '”'),
            };
            text.push(open);
            children.iter().for_each(|child| push_text(child, text));
            text.push(close);
        }
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _)
        | Inline::Span(_, children) => children.iter().for_each(|child| push_text(child, text)),
        Inline::RawInline(..) | Inline::Note(_) => {}
    }
}

/// Inlines joined with the reference builder's rules: adjacent strings and
/// like emphasis merge, and runs of spaces and breaks collapse.
#[derive(Default)]
pub(super) struct Inlines(pub Vec<Inline>, pub(super) bool);

impl Inlines {
    pub(super) fn separate_next(&mut self) {
        self.1 = true;
    }

    pub(super) fn trim_trailing_space(&mut self) {
        if self
            .0
            .last()
            .is_some_and(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
        {
            self.0.pop();
        }
    }

    pub(super) fn push(&mut self, inline: Inline) {
        if std::mem::replace(&mut self.1, false) {
            self.0.push(inline);
            return;
        }
        let Some(last) = self.0.pop() else {
            self.0.push(inline);
            return;
        };
        match (last, inline) {
            (Inline::Space, Inline::Space) => self.0.push(Inline::Space),
            (Inline::Space | Inline::SoftBreak, Inline::SoftBreak)
            | (Inline::SoftBreak, Inline::Space) => self.0.push(Inline::SoftBreak),
            (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {
                self.0.push(Inline::LineBreak)
            }
            (Inline::Str(mut left), Inline::Str(right)) => {
                left.push_str(&right);
                self.0.push(Inline::Str(left));
            }
            (Inline::Emph(left), Inline::Emph(right)) => {
                self.0.push(Inline::Emph(meld(left, right)))
            }
            (Inline::Strong(left), Inline::Strong(right)) => {
                self.0.push(Inline::Strong(meld(left, right)))
            }
            (Inline::Subscript(left), Inline::Subscript(right)) => {
                self.0.push(Inline::Subscript(meld(left, right)))
            }
            (Inline::Superscript(left), Inline::Superscript(right)) => {
                self.0.push(Inline::Superscript(meld(left, right)))
            }
            (Inline::Underline(left), Inline::Underline(right)) => {
                self.0.push(Inline::Underline(meld(left, right)))
            }
            (Inline::Strikeout(left), Inline::Strikeout(right)) => {
                self.0.push(Inline::Strikeout(meld(left, right)))
            }
            (last, inline) => {
                self.0.push(last);
                self.0.push(inline);
            }
        }
    }

    /// Append a sequence, merging only at the junction.
    pub(super) fn append(&mut self, inlines: Vec<Inline>) {
        let mut inlines = inlines.into_iter();
        if let Some(first) = inlines.next() {
            self.push(first);
            self.0.extend(inlines);
        }
    }
}

/// The contents of two like elements side by side, not merged further.
fn meld(mut left: Vec<Inline>, right: Vec<Inline>) -> Vec<Inline> {
    left.extend(right);
    left
}

/// Wrap the trimmed inlines, keeping a leading and trailing space outside.
fn extract_spaces(wrap: fn(Vec<Inline>) -> Inline, inlines: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: Option<&Inline>| match inline {
        Some(Inline::Space) => Some(Inline::Space),
        Some(Inline::SoftBreak) => Some(Inline::SoftBreak),
        _ => None,
    };
    let left = is_space(inlines.first());
    let right = is_space(inlines.last());
    let mut wrapped = Inlines::default();
    wrapped.append(left.into_iter().collect());
    wrapped.push(wrap(trim(inlines)));
    if let Some(right) = right {
        wrapped.push(right);
    }
    wrapped.0
}

fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_space(inline)).count();
    inlines.drain(..leading);
    inlines
}

fn soft_breaks_to_spaces(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::SoftBreak => *inline = Inline::Space,
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => soft_breaks_to_spaces(children),
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Context {
    /// The whole field; blank lines and `\par` end a paragraph.
    Top,
    /// Inside braces; stops before the closing brace.
    Group,
    /// Inside ``` `` ```; stops before `''`.
    DoubleQuote,
    /// Inside `` ` ``; stops before a `'` not followed by a letter.
    SingleQuote,
    /// Inside `“`; stops before `”`.
    CurlyDoubleQuote,
    /// Inside `‘`; stops before a `’` not followed by a letter.
    CurlySingleQuote,
}

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    End,
    Paragraph,
    Brace,
    Quote,
}

/// Groups, quotes and command arguments nested deeper than this are not
/// parsed; the rest of the field is kept as literal text instead.
const MAX_NESTING: usize = 256;

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
    depth: usize,
    /// Number of `\enquote` commands around the current position.
    quotes: usize,
    /// Closing delimiters already known to be missing from a position on,
    /// so that repeated unclosed math does not rescan the field.
    missing_close: Vec<(String, usize)>,
    /// Set when the field cannot be parsed; parsing stops at once.
    failed: bool,
}

fn is_ordinary(c: char) -> bool {
    !matches!(
        c,
        ' ' | '\t'
            | '\n'
            | '%'
            | '{'
            | '}'
            | '$'
            | '~'
            | '-'
            | '`'
            | '\''
            | '\\'
            | '#'
            | '‘'
            | '’'
            | '“'
            | '”'
    )
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(index, c)| self.peek_at(index) == Some(c))
    }

    /// A newline, optional blanks, and another newline.
    fn at_blank_line(&self) -> bool {
        if self.peek() != Some('\n') {
            return false;
        }
        let mut offset = 1;
        while matches!(self.peek_at(offset), Some(' ' | '\t')) {
            offset += 1;
        }
        self.peek_at(offset) == Some('\n')
    }

    /// Parse inlines into `out` until the context's terminator, which is
    /// consumed except for a closing quote.
    fn inlines(&mut self, out: &mut Inlines, context: Context) -> Stop {
        if self.depth >= MAX_NESTING {
            out.push(Inline::Str(self.chars[self.pos..].iter().collect()));
            self.pos = self.chars.len();
            return Stop::End;
        }
        self.depth += 1;
        let stop = self.inlines_within(out, context);
        self.depth -= 1;
        stop
    }

    fn inlines_within(&mut self, out: &mut Inlines, context: Context) -> Stop {
        loop {
            let Some(c) = self.peek() else {
                return Stop::End;
            };
            match context {
                Context::Top if self.at_blank_line() => {
                    while matches!(self.peek(), Some(' ' | '\t' | '\n')) {
                        self.pos += 1;
                    }
                    return Stop::Paragraph;
                }
                Context::Group if c == '}' => {
                    self.pos += 1;
                    return Stop::Brace;
                }
                // A closing brace ends an open quote without closing it.
                Context::DoubleQuote
                | Context::SingleQuote
                | Context::CurlyDoubleQuote
                | Context::CurlySingleQuote
                    if c == '}' =>
                {
                    return Stop::End;
                }
                Context::DoubleQuote if self.starts_with("''") => return Stop::Quote,
                Context::CurlyDoubleQuote if c == '”' => return Stop::Quote,
                Context::SingleQuote | Context::CurlySingleQuote
                    if c == (if context == Context::SingleQuote {
                        '\''
                    } else {
                        '’'
                    }) && !self.peek_at(1).is_some_and(char::is_alphabetic) =>
                {
                    return Stop::Quote;
                }
                _ => {}
            }
            if context == Context::Top
                && self.starts_with("\\par")
                && !self.peek_at(4).is_some_and(|c| c.is_ascii_alphabetic())
            {
                self.pos += 4;
                self.skip_blanks();
                return Stop::Paragraph;
            }
            self.inline(out);
        }
    }

    fn skip_blanks(&mut self) -> String {
        let start = self.pos;
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn inline(&mut self, out: &mut Inlines) {
        let Some(c) = self.peek() else {
            return;
        };
        match c {
            ' ' | '\t' => {
                self.skip_blanks();
                out.push(Inline::Space);
            }
            '\n' => {
                self.pos += 1;
                out.push(Inline::SoftBreak);
            }
            '%' => {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.pos += 1;
                }
            }
            '{' => {
                self.pos += 1;
                let mut group = Inlines::default();
                if self.inlines(&mut group, Context::Group) != Stop::Brace {
                    self.fail();
                }
                match single_group(group.0) {
                    Ok(inner) => out.push(Inline::Span(Attr::empty(), inner)),
                    Err(group) if group.is_empty() => {}
                    Err(group) => out.push(Inline::Span(Attr::empty(), group)),
                }
            }
            // An unbalanced closing brace (a comment hid its opener).
            '}' => self.fail(),
            '$' => self.dollar_math(out),
            '~' => {
                self.pos += 1;
                out.push(Inline::Str(NBSP.into()));
            }
            '-' => {
                let dash = if self.starts_with("---") {
                    self.pos += 3;
                    "—"
                } else if self.starts_with("--") {
                    self.pos += 2;
                    "–"
                } else {
                    self.pos += 1;
                    "-"
                };
                out.push(Inline::Str(dash.into()));
            }
            '`' | '“' | '‘' => self.quoted(out),
            '\'' => {
                if self.starts_with("''") {
                    self.pos += 2;
                    out.push(Inline::Str("”".into()));
                } else {
                    self.pos += 1;
                    out.push(Inline::Str("’".into()));
                }
            }
            '\\' => self.command(out),
            // A macro parameter such as `#1` cannot appear in a field.
            '#' if self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) => self.fail(),
            _ => {
                let start = self.pos;
                // The first character may be a lone `#`.
                self.pos += 1;
                while self.peek().is_some_and(is_ordinary) {
                    self.pos += 1;
                }
                out.push(Inline::Str(self.chars[start..self.pos].iter().collect()));
            }
        }
    }

    fn quoted(&mut self, out: &mut Inlines) {
        let (context, open, kind, width) = if self.starts_with("``") {
            (Context::DoubleQuote, "“", QuoteType::DoubleQuote, 2)
        } else if self.starts_with("“") {
            (Context::CurlyDoubleQuote, "“", QuoteType::DoubleQuote, 1)
        } else if self.starts_with("‘") {
            (Context::CurlySingleQuote, "‘", QuoteType::SingleQuote, 1)
        } else {
            (Context::SingleQuote, "‘", QuoteType::SingleQuote, 1)
        };
        self.pos += width;
        let mut inner = Inlines::default();
        if self.inlines(&mut inner, context) == Stop::Quote {
            self.pos += width;
            out.push(Inline::Quoted(kind, inner.0));
        } else {
            out.push(Inline::Str(open.into()));
            out.append(inner.0);
        }
    }

    /// Raw text up to `close`, which is consumed; `None` leaves the position.
    fn raw_until(&mut self, close: &str) -> Option<String> {
        let start = self.pos;
        if self
            .missing_close
            .iter()
            .any(|(missing, from)| missing == close && start >= *from)
        {
            return None;
        }
        let mut text = String::new();
        while self.pos < self.chars.len() {
            if self.starts_with(close) {
                self.pos += close.chars().count();
                return Some(text);
            }
            let c = self.chars[self.pos];
            text.push(c);
            self.pos += 1;
            if c == '\\' {
                if let Some(next) = self.peek() {
                    text.push(next);
                    self.pos += 1;
                }
            }
        }
        self.pos = start;
        self.missing_close.push((close.to_owned(), start));
        None
    }

    /// `$$…$$` display math, else `$…$` inline math (so an unclosed `$$`
    /// is empty inline math); an unclosed `$` fails the field.
    fn dollar_math(&mut self, out: &mut Inlines) {
        if self.starts_with("$$") {
            self.pos += 2;
            match self.raw_until("$$") {
                Some(math) => out.push(Inline::Math(MathType::DisplayMath, math.trim().to_owned())),
                None => out.push(Inline::Math(MathType::InlineMath, String::new())),
            }
            return;
        }
        self.pos += 1;
        match self.inline_math().or_else(|| self.raw_until("$")) {
            Some(math) => out.push(Inline::Math(MathType::InlineMath, math.trim().to_owned())),
            None => self.fail(),
        }
    }

    /// Source up to a `$` outside braces.
    fn inline_math(&mut self) -> Option<String> {
        let start = self.pos;
        let mut depth = 0usize;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.pos += 1,
                '{' => depth += 1,
                '}' if depth == 0 => break,
                '}' => depth -= 1,
                '$' if depth == 0 => {
                    let math = self.chars[start..self.pos].iter().collect();
                    self.pos += 1;
                    return Some(math);
                }
                _ => {}
            }
            self.pos += 1;
        }
        self.pos = start;
        None
    }

    fn fail(&mut self) {
        self.failed = true;
        self.pos = self.chars.len();
    }

    /// One command argument: a group's contents, one command, one word, or
    /// one other inline.
    fn token(&mut self) -> Vec<Inline> {
        if self.depth >= MAX_NESTING {
            return Vec::new();
        }
        self.depth += 1;
        let token = self.token_within();
        self.depth -= 1;
        token
    }

    fn token_within(&mut self) -> Vec<Inline> {
        let mut out = Inlines::default();
        match self.peek() {
            None | Some(' ' | '\t' | '\n' | '}' | '~') => {}
            Some('{') => {
                self.pos += 1;
                if self.inlines(&mut out, Context::Group) != Stop::Brace {
                    self.fail();
                }
                out.0 = single_group(out.0).unwrap_or_else(|group| group);
            }
            Some('\\') => self.command(&mut out),
            Some(c) if c.is_alphanumeric() => {
                let start = self.pos;
                while self.peek().is_some_and(char::is_alphanumeric) {
                    self.pos += 1;
                }
                out.push(Inline::Str(self.chars[start..self.pos].iter().collect()));
            }
            // Any other single character is taken literally, without
            // smart punctuation.
            Some(c) => {
                self.pos += 1;
                out.push(Inline::Str(c.to_string()));
            }
        }
        out.0
    }

    /// Raw brace group text including the braces.
    fn raw_group(&mut self, open: char, close: char) -> Option<String> {
        if self.peek() != Some(open) {
            return None;
        }
        let start = self.pos;
        let mut depth = 0usize;
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '\\' {
                self.pos += 1;
            } else if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(
                        self.chars[start..self.pos.min(self.chars.len())]
                            .iter()
                            .collect(),
                    );
                }
            }
        }
        if open == '{' {
            self.fail();
        } else {
            self.pos = start;
        }
        None
    }

    fn braced_text(&mut self) -> String {
        match self.raw_group('{', '}') {
            Some(group) => {
                let inner: Vec<char> = group.chars().collect();
                inner[1..inner.len() - 1].iter().collect()
            }
            None => String::new(),
        }
    }

    fn command(&mut self, out: &mut Inlines) {
        let start = self.pos;
        self.pos += 1;
        let Some(c) = self.peek() else {
            out.push(Inline::Str("\\".into()));
            return;
        };
        if !c.is_ascii_alphabetic() {
            self.pos += 1;
            self.control_symbol(c, start, out);
            return;
        }
        let name_start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let name: String = self.chars[name_start..self.pos].iter().collect();
        if self.typeset_verbatim(&name, out) {
            return;
        }
        let starred = self.peek() == Some('*');
        if crate::latex::reader::is_quantity(&name) {
            let arguments_start = self.pos;
            loop {
                let before = self.pos;
                self.skip_blanks();
                if self.raw_group('[', ']').is_none() && self.raw_group('{', '}').is_none() {
                    self.pos = before;
                    break;
                }
            }
            let arguments: String = self.chars[arguments_start..self.pos].iter().collect();
            match crate::latex::reader::quantity_inlines(&name, &arguments) {
                Some(inlines) => out.append(inlines),
                None => out.push(Inline::RawInline(
                    "latex".into(),
                    self.chars[start..self.pos].iter().collect(),
                )),
            }
            return;
        }
        let acronym_form = match name.as_str() {
            "Ac" | "Gls" | "ac" | "gls" => Some("singular+short"),
            "Acp" | "Glspl" | "acp" | "glspl" => Some("plural+short"),
            "Acf" | "Acrfull" | "acf" | "acrfull" => Some("singular+full"),
            "Acs" | "Acrshort" | "acs" | "acrshort" => Some("singular+abbrv"),
            "Acsp" | "acsp" => Some("plural+abbrv"),
            "Acl" | "Acrlong" | "acl" | "acrlong" => Some("singular+long"),
            _ => None,
        };
        if let Some(form) = acronym_form {
            self.pos += usize::from(starred);
            let label = self.braced_text();
            let shown = if form.starts_with("plural") {
                format!("{label}s")
            } else {
                label.clone()
            };
            out.push(Inline::Span(
                Attr {
                    identifier: String::new(),
                    classes: Vec::new(),
                    key_values: vec![
                        ("acronym-label".into(), label),
                        ("acronym-form".into(), form.into()),
                    ],
                },
                vec![Inline::Str(shown)],
            ));
            return;
        }
        if let Some(command) = citations::command(&name, starred) {
            self.pos += usize::from(starred);
            match self.citation(&command, start) {
                Some(citation) => out.push(citation),
                None => self.raw_command(start, out),
            }
            return;
        }
        if starred && name != "enquote" {
            self.raw_command(start, out);
            return;
        }
        self.skip_blanks();
        if let Some(mark) = accent_mark(&name) {
            self.accent(mark, mark, out);
            return;
        }
        if let Some(text) = letter(&name) {
            out.push(Inline::Str(text.into()));
            return;
        }
        let wrap: Option<fn(Vec<Inline>) -> Inline> = match name.as_str() {
            "emph" | "textit" => Some(Inline::Emph),
            "textbf" => Some(Inline::Strong),
            "textsc" => Some(Inline::SmallCaps),
            "textsuperscript" => Some(Inline::Superscript),
            "textsubscript" => Some(Inline::Subscript),
            "underline" => Some(Inline::Underline),
            "uline" => Some(Inline::Underline),
            "sout" | "st" => Some(Inline::Strikeout),
            "hl" => Some(|inlines| Inline::Span(class("mark"), inlines)),
            "autocap" => Some(|inlines| Inline::Span(Attr::empty(), inlines)),
            "mkbibparens" => Some(|inlines| enclosed("(", inlines, ")")),
            "mkbibbrackets" => Some(|inlines| enclosed("[", inlines, "]")),
            "textsf" => Some(|inlines| Inline::Span(class("sans-serif"), inlines)),
            "textrm" => Some(|inlines| Inline::Span(class("roman"), inlines)),
            "textup" => Some(|inlines| Inline::Span(class("upright"), inlines)),
            "textmd" => Some(|inlines| Inline::Span(class("medium"), inlines)),
            "textnormal" => Some(|inlines| Inline::Span(class("nodecor"), inlines)),
            "textsl" => Some(Inline::Emph),
            "mkbibquote" => Some(|inlines| {
                Inline::Span(
                    Attr::empty(),
                    vec![Inline::Quoted(QuoteType::DoubleQuote, inlines)],
                )
            }),
            "mkbibemph" | "mkbibitalic" => {
                Some(|inlines| Inline::Span(Attr::empty(), vec![Inline::Emph(inlines)]))
            }
            "mkbibbold" => {
                Some(|inlines| Inline::Span(Attr::empty(), vec![Inline::Strong(inlines)]))
            }
            _ => None,
        };
        if let Some(wrap) = wrap {
            let argument = self.token();
            // Font commands move edge spaces outside the formatted text.
            let spaces_outside = !matches!(
                name.as_str(),
                "underline"
                    | "uline"
                    | "hl"
                    | "autocap"
                    | "mkbibparens"
                    | "mkbibbrackets"
                    | "mkbibquote"
                    | "mkbibemph"
                    | "mkbibitalic"
                    | "mkbibbold"
            );
            if spaces_outside {
                out.append(extract_spaces(wrap, argument));
            } else {
                out.push(wrap(argument));
            }
            return;
        }
        match name.as_str() {
            "begin" if self.peek() == Some('{') => {
                let environment = self.braced_text();
                let math = crate::latex::reader::is_math_environment(&environment)
                    .then(|| self.raw_until(&format!("\\end{{{environment}}}")))
                    .flatten()
                    .and_then(|contents| {
                        crate::latex::reader::math_environment(&environment, &contents)
                    });
                if let Some(math) = math {
                    out.push(math);
                } else {
                    out.trim_trailing_space();
                    out.separate_next();
                }
            }
            "end" if self.peek() == Some('{') => {
                self.braced_text();
                out.trim_trailing_space();
                out.separate_next();
                self.skip_blanks();
            }
            "hskip" | "vskip" => {
                self.skip_blanks();
                self.skip_latex_length();
                loop {
                    let before = self.pos;
                    self.skip_blanks();
                    let word_start = self.pos;
                    while self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
                        self.pos += 1;
                    }
                    let word: String = self.chars[word_start..self.pos].iter().collect();
                    if !matches!(word.as_str(), "plus" | "minus") {
                        self.pos = before;
                        break;
                    }
                    self.skip_blanks();
                    self.skip_latex_length();
                }
                let raw: String = self.chars[start..self.pos].iter().collect();
                out.push(Inline::RawInline("latex".into(), raw));
            }
            "item" => {
                self.raw_group('[', ']');
                out.separate_next();
            }
            "texttt" => {
                let argument = self.token();
                out.push(Inline::Code(Attr::empty(), stringify(&argument)));
            }
            "enquote" => {
                let single = self.peek() == Some('*');
                self.pos += usize::from(single);
                let kind = if single || self.quotes % 2 == 1 {
                    QuoteType::SingleQuote
                } else {
                    QuoteType::DoubleQuote
                };
                self.quotes += 1;
                let argument = self.token();
                self.quotes -= 1;
                out.push(Inline::Quoted(kind, argument));
            }
            "bibstring" => {
                let key = self.braced_text();
                out.push(Inline::Str(super::reference::resolve_key(&key).to_owned()));
            }
            "foreignlanguage" if self.peek() == Some('{') => {
                let name = self.braced_text();
                let text = self.token();
                out.push(match languages::tag(name.trim()) {
                    Some(tag) => styled("lang", tag, text),
                    None => Inline::Span(Attr::empty(), text),
                });
            }
            _ if self.peek() == Some('{')
                && name.strip_prefix("text").and_then(languages::tag).is_some() =>
            {
                let tag = name.strip_prefix("text").and_then(languages::tag);
                let text = self.token();
                out.push(styled("lang", tag.unwrap_or_default(), text));
            }
            "textcolor" | "colorbox" if matches!(self.peek(), Some('{' | '[')) => {
                self.raw_group('[', ']');
                let color = self.braced_text();
                let text = self.token();
                let property = if name == "textcolor" {
                    "color"
                } else {
                    "background-color"
                };
                out.push(styled("style", &format!("{property}: {color}"), text));
            }
            "footnote" | "thanks" if self.peek() == Some('{') => {
                let content = trim(self.token());
                let blocks = if content.is_empty() {
                    Vec::new()
                } else {
                    vec![Block::Para(content)]
                };
                out.push(Inline::Note(blocks));
            }
            "nocite" | "footnotetext" => {
                self.braced_text();
            }
            "footnotemark" => {}
            // At the start of a field these are read as blocks and dropped.
            "hspace" | "newcommand" | "renewcommand" | "providecommand" if out.0.is_empty() => {
                self.macro_name();
                self.raw_command(start, &mut Inlines::default());
                self.skip_blanks();
            }
            "newcommand" | "renewcommand" | "providecommand" | "def" => {
                self.macro_name();
                self.raw_command(start, out);
            }
            "em" | "it" | "sl" | "itshape" | "slshape" | "bf" | "bfseries" | "scshape" | "tt"
            | "ttfamily" | "rm" => {
                // A declaration applies to the rest of the enclosing group,
                // whose closing brace is left for the caller.
                let mut rest = Inlines::default();
                if self.inlines(&mut rest, Context::Group) == Stop::Brace {
                    self.pos -= 1;
                }
                let rest = rest.0;
                match name.as_str() {
                    "bf" | "bfseries" => out.push(Inline::Strong(rest)),
                    "scshape" => out.push(Inline::SmallCaps(rest)),
                    "tt" | "ttfamily" => {
                        out.push(Inline::Code(Attr::empty(), stringify(&rest)));
                    }
                    "rm" => out.append(rest),
                    _ => out.push(Inline::Emph(rest)),
                }
            }
            "uppercase" | "MakeUppercase" | "lowercase" | "MakeLowercase" => {
                let mut argument = self.token();
                change_case(
                    &mut argument,
                    matches!(name.as_str(), "uppercase" | "MakeUppercase"),
                );
                out.append(argument);
            }
            "url" => {
                let url = self.braced_text();
                out.push(Inline::Link(
                    class("uri"),
                    vec![Inline::Str(url.clone())],
                    Target {
                        url,
                        title: String::new(),
                    },
                ));
            }
            "href" => {
                let url = self.braced_text();
                let text = self.token();
                out.push(Inline::Link(
                    Attr::empty(),
                    text,
                    Target {
                        url,
                        title: String::new(),
                    },
                ));
            }
            "newline" => out.push(Inline::LineBreak),
            "ensuremath" => {
                let math = self.braced_text();
                out.push(Inline::Math(MathType::InlineMath, math));
            }
            "nolinkurl" => {
                let url = self.braced_text();
                out.push(Inline::Code(Attr::empty(), url));
            }
            _ => self.raw_command(start, out),
        }
    }

    /// A signed TeX length, including a control-word length such as `\\textwidth`.
    fn skip_latex_length(&mut self) {
        if matches!(self.peek(), Some('+' | '-')) {
            self.pos += 1;
        }
        if self.peek() == Some('\\') {
            self.pos += 1;
            while self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
                self.pos += 1;
            }
            return;
        }
        let mut number = false;
        while self
            .peek()
            .is_some_and(|ch| ch.is_ascii_digit() || ch == '.')
        {
            number |= self.peek().is_some_and(|ch| ch.is_ascii_digit());
            self.pos += 1;
        }
        if number {
            while self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
                self.pos += 1;
            }
        }
    }

    /// The unbraced name of a macro that is being defined.
    fn macro_name(&mut self) {
        if self.peek() == Some('\\') {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.pos += 1;
            }
        }
    }

    /// Keep an unknown command, whose name has been read, with a star and its
    /// bracket and brace arguments.
    fn raw_command(&mut self, start: usize, out: &mut Inlines) {
        if self.peek() == Some('*') {
            self.pos += 1;
        }
        self.skip_blanks();
        loop {
            let before = self.pos;
            self.skip_blanks();
            if self.raw_group('[', ']').is_none() && self.raw_group('{', '}').is_none() {
                self.pos = before;
                break;
            }
        }
        let raw = self.chars[start..self.pos].iter().collect();
        out.push(Inline::RawInline("latex".into(), raw));
    }

    /// `\verb` and `\lstinline` with their own delimiters.
    fn typeset_verbatim(&mut self, name: &str, out: &mut Inlines) -> bool {
        if !matches!(name, "verb" | "lstinline") {
            return false;
        }
        let Some(open) = self.peek().filter(|open| !open.is_whitespace()) else {
            return false;
        };
        let close = if open == '{' { '}' } else { open };
        let rest = &self.chars[self.pos + 1..];
        let Some(length) = rest.iter().position(|c| *c == close) else {
            return false;
        };
        out.push(Inline::Code(Attr::empty(), rest[..length].iter().collect()));
        self.pos += length + 2;
        true
    }

    fn control_symbol(&mut self, c: char, start: usize, out: &mut Inlines) {
        let literal = match c {
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => Some(c.to_string()),
            ',' => Some("\u{2006}".into()),
            ' ' | '\n' => Some(NBSP.into()),
            '-' => Some("\u{ad}".into()),
            '/' | '@' => Some(String::new()),
            _ => None,
        };
        if let Some(literal) = literal {
            if !literal.is_empty() {
                out.push(Inline::Str(literal));
            }
            if matches!(c, ' ' | '\n') {
                self.skip_blanks();
            }
            return;
        }
        if let Some(mark) = accent_mark(&c.to_string()) {
            let fallback = match c {
                '\'' | '`' | '^' | '~' => c,
                _ => mark,
            };
            self.accent(mark, fallback, out);
            return;
        }
        match c {
            '\\' => {
                self.raw_group('[', ']');
                out.push(Inline::LineBreak);
            }
            '(' | '[' => {
                let (close, kind) = if c == '(' {
                    ("\\)", MathType::InlineMath)
                } else {
                    ("\\]", MathType::DisplayMath)
                };
                match self.raw_until(close) {
                    Some(math) => out.push(Inline::Math(kind, math.trim().to_owned())),
                    None => self.fail(),
                }
            }
            _ => out.push(Inline::RawInline(
                "latex".into(),
                self.chars[start..self.pos].iter().collect(),
            )),
        }
    }

    /// Apply an accent to the next token; with no token, `fallback` stands
    /// alone.
    fn accent(&mut self, mark: char, fallback: char, out: &mut Inlines) {
        let mut argument = self.token();
        match argument.first_mut() {
            Some(Inline::Str(text)) => {
                let mut chars = text.chars();
                if let Some(base) = chars.next() {
                    let rest: String = chars.collect();
                    *text = match compose(base, mark) {
                        Some(composed) => format!("{composed}{rest}"),
                        None => format!("{base}{mark}{rest}"),
                    };
                }
                out.append(argument);
            }
            None => out.push(Inline::Str(fallback.to_string())),
            Some(_) => out.append(argument),
        }
    }
}

/// `\MakeUppercase` and friends: change the case of every string.
fn change_case(inlines: &mut [Inline], upper: bool) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => {
                *text = if upper {
                    text.to_uppercase()
                } else {
                    text.to_lowercase()
                }
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => change_case(children, upper),
            _ => {}
        }
    }
}

/// The contents of a brace group that holds nothing but another group.
fn single_group(mut inlines: Vec<Inline>) -> Result<Vec<Inline>, Vec<Inline>> {
    match inlines.as_mut_slice() {
        [Inline::Span(attr, children)] if *attr == Attr::empty() => Ok(std::mem::take(children)),
        _ => Err(inlines),
    }
}

fn enclosed(open: &str, inlines: Vec<Inline>, close: &str) -> Inline {
    let mut content = Inlines(vec![Inline::Str(open.to_owned())], false);
    content.append(inlines);
    content.push(Inline::Str(close.to_owned()));
    Inline::Span(Attr::empty(), content.0)
}

fn styled(key: &str, value: &str, inlines: Vec<Inline>) -> Inline {
    let mut attr = Attr::empty();
    attr.key_values.push((key.to_owned(), value.to_owned()));
    Inline::Span(attr, inlines)
}

fn class(name: &str) -> Attr {
    Attr {
        identifier: String::new(),
        classes: vec![name.into()],
        key_values: Vec::new(),
    }
}

fn accent_mark(name: &str) -> Option<char> {
    Some(match name {
        "`" => '\u{300}',
        "'" => '\u{301}',
        "^" => '\u{302}',
        "~" => '\u{303}',
        "=" => '\u{304}',
        "u" => '\u{306}',
        "." => '\u{307}',
        "\"" => '\u{308}',
        "r" => '\u{30a}',
        "H" => '\u{30b}',
        "v" => '\u{30c}',
        "d" => '\u{323}',
        "c" => '\u{327}',
        "k" => '\u{328}',
        "b" => '\u{331}',
        "t" => '\u{361}',
        _ => return None,
    })
}

fn letter(name: &str) -> Option<&'static str> {
    Some(match name {
        "ss" => "ß",
        "o" => "ø",
        "O" => "Ø",
        "aa" => "å",
        "AA" => "Å",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "l" => "ł",
        "L" => "Ł",
        "i" => "ı",
        "j" => "ȷ",
        "LaTeX" => "LaTeX",
        // Pandoc reads the fields without access to the clock.
        "today" => "1970-01-01",
        "TeX" => "TeX",
        "ldots" | "dots" => "…",
        "textquotedblleft" => "“",
        "textquotedblright" => "”",
        "textquoteleft" => "‘",
        "textquoteright" => "’",
        "guillemotleft" => "«",
        "guillemotright" => "»",
        "guilsinglleft" => "‹",
        "guilsinglright" => "›",
        "quotedblbase" => "„",
        "quotesinglbase" => ",",
        "textquotesingle" => "'",
        "textquotedbl" => "\"",
        "textbullet" => "•",
        "textonehalf" => "½",
        "textmu" => "μ",
        "textyen" => "¥",
        "textsection" => "§",
        "textparagraph" => "¶",
        "textsterling" => "£",
        "S" => "§",
        "P" => "¶",
        "copyright" => "©",
        "textregistered" => "®",
        "textdegree" => "°",
        "textasciitilde" => "~",
        "textasciicircum" => "^",
        "textbackslash" => "\\",
        "textless" => "<",
        "textgreater" => ">",
        "pounds" => "£",
        "euro" => "€",
        "slash" => "/",
        "hyphen" => "-",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<Inline> {
        paragraphs(text).unwrap().concat()
    }

    fn s(text: &str) -> Inline {
        Inline::Str(text.into())
    }

    #[test]
    fn accents_compose_and_merge_with_neighbors() {
        assert_eq!(
            read("G\\\"odel \\v Cech \\'{E}cole"),
            [
                s("Gödel"),
                Inline::Space,
                s("Čech"),
                Inline::Space,
                s("École")
            ]
        );
        assert_eq!(read("\\'{\\i}"), [s("ı\u{301}")]);
    }

    #[test]
    fn groups_become_spans_and_empty_groups_vanish() {
        assert_eq!(
            read("{}x {B}y"),
            [
                s("x"),
                Inline::Space,
                Inline::Span(Attr::empty(), vec![s("B")]),
                s("y")
            ]
        );
    }

    #[test]
    fn paragraphs_split_on_blank_lines_and_par() {
        assert_eq!(paragraphs("a\n\nb \\par c").unwrap().len(), 3);
        assert_eq!(paragraphs("cost 5$ only"), None);
    }

    #[test]
    fn siunitx_commands_match_the_latex_reader() {
        assert_eq!(read(r"\SI{3}{\second}"), [s("3\u{a0}s")]);
        assert_eq!(
            read(r"\SI{5}{\kilo\meter\per\second}"),
            [s("5\u{a0}km\u{a0}s"), Inline::Superscript(vec![s("−1")])]
        );
        assert_eq!(read(r"\qty{4}{\milli\metre}"), [s("4\u{a0}mm")]);
        assert_eq!(
            read(r"\unit{\meter\squared}"),
            [s("m"), Inline::Superscript(vec![s("2")])]
        );
        assert_eq!(read(r"\si{\degreeCelsius}"), [s("°C")]);
        assert_eq!(read(r"\SIrange{1}{2}{\meter}"), [s("1\u{a0}m–2\u{a0}m")]);
        assert_eq!(read(r"\ang{45}"), [s("45°")]);
        assert_eq!(
            read(r"\num{1.5e-3}"),
            [s("1.5\u{a0}×\u{a0}10"), Inline::Superscript(vec![s("−3")])]
        );
        assert_eq!(read(r"\num{-2}"), [s("−2")]);
    }

    #[test]
    fn bibliography_environments_and_skip_lengths_match_pandoc() {
        assert_eq!(read(r"\begin{quote}quoted\end{quote}"), [s("quoted")]);
        assert_eq!(
            read(r"\begin{equation}x^2 + y\end{equation}"),
            [Inline::Math(
                MathType::DisplayMath,
                "\\begin{equation}\nx^2 + y\n\\end{equation}".into()
            )]
        );
        assert_eq!(
            read(r"\begin{align*}x\end{align*}"),
            [Inline::Math(
                MathType::DisplayMath,
                "\\begin{align*}\nx\n\\end{align*}".into()
            )]
        );
        assert_eq!(
            read(r"\begin{itemize}\item one\item[label]two\end{itemize}"),
            [s("one"), s("two")]
        );
        assert_eq!(
            read(r"\hskip 1.5cm plus 2pt minus 1pt"),
            [Inline::RawInline(
                "latex".into(),
                "\\hskip 1.5cm plus 2pt minus 1pt".into()
            )]
        );
        assert_eq!(
            read(r"\hskip-3pt"),
            [Inline::RawInline("latex".into(), "\\hskip-3pt".into())]
        );
    }

    #[test]
    fn unknown_commands_stay_raw_with_their_arguments() {
        assert_eq!(
            read("\\relax x \\mbox{box} y"),
            [
                Inline::RawInline("latex".into(), "\\relax ".into()),
                s("x"),
                Inline::Space,
                Inline::RawInline("latex".into(), "\\mbox{box}".into()),
                Inline::Space,
                s("y")
            ]
        );
    }
}
