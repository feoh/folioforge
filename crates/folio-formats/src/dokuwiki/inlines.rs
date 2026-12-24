//! DokuWiki inline rules, tried in Pandoc 3.14's order: whitespace, forced
//! line break, `**`/`//`/`__`, `<nowiki>`, `%%`, `[[link]]`, `{{media}}`,
//! `''`, `<sub>`/`<sup>`/`<del>`, `((footnote))`, `<php>`/`<html>`, bare URI,
//! `<e-mail>`, `~~NOTOC~~`/`~~NOCACHE~~`, words and character references,
//! smart punctuation, then any other single character.
use super::builder::{Inlines, stringify, text};
use super::links::{link_target, media_target};
use super::reader::{Construct, MAX_NESTING, Parser, QuoteContext};
use super::uri::{character_reference, email_address, uri};
use folio_core::model::{Attr, Block, Inline, MathType, QuoteType, Target};

type InlineResult = Option<(Inlines, usize)>;

fn is_space_char(ch: Option<char>) -> bool {
    matches!(ch, Some(' ' | '\t'))
}

/// Pandoc's `isSpaceChar`: the characters `nonspaceChar` refuses.
fn is_space_or_newline(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

/// Haskell `isAlphaNum` (letters and numbers in every script).
fn is_alphanumeric(ch: char) -> bool {
    ch.is_alphabetic() || ch.is_numeric()
}

impl Parser {
    /// `inline`: a soft line break or any other inline.
    pub(super) fn inline(&mut self, at: usize) -> InlineResult {
        self.endline(at).or_else(|| self.inline_prime(at))
    }

    /// `inline'`: every inline except a soft line break. A complete
    /// `<code>`/`<file>` tag is a block and is never read as inline text.
    pub(super) fn inline_prime(&mut self, at: usize) -> InlineResult {
        self.at(at)?;
        if self.code_tag(at).is_some() {
            return None;
        }
        self.whitespace(at)
            .or_else(|| self.forced_break(at))
            .or_else(|| self.styled(Construct::Strong, at, "**", "**"))
            .or_else(|| self.styled(Construct::Emph, at, "//", "//"))
            .or_else(|| self.styled(Construct::Underline, at, "__", "__"))
            .or_else(|| self.nowiki(at))
            .or_else(|| self.percent(at))
            .or_else(|| self.link(at))
            .or_else(|| self.media(at))
            .or_else(|| self.styled(Construct::Monospace, at, "''", "''"))
            .or_else(|| self.styled(Construct::Subscript, at, "<sub>", "</sub>"))
            .or_else(|| self.styled(Construct::Superscript, at, "<sup>", "</sup>"))
            .or_else(|| self.styled(Construct::Strikeout, at, "<del>", "</del>"))
            .or_else(|| self.styled(Construct::Footnote, at, "((", "))"))
            .or_else(|| self.raw_inline(at, "<php>", "</php>", true))
            .or_else(|| self.raw_inline(at, "<html>", "</html>", false))
            .or_else(|| self.bare_uri(at))
            .or_else(|| self.angle_email(at))
            .or_else(|| self.macro_word(at))
            .or_else(|| self.word(at))
            .or_else(|| self.smart_punctuation(at))
            .or_else(|| self.dollar_math(at))
            .or_else(|| self.symbol(at))
    }

    fn endline(&self, at: usize) -> InlineResult {
        let mut position = at;
        while is_space_char(self.at(position)) {
            position += 1;
        }
        if self.at(position) != Some('\n') || self.at(position + 1) == Some('\n') {
            return None;
        }
        Some((Inlines::one(Inline::SoftBreak), position + 1))
    }

    fn whitespace(&self, at: usize) -> InlineResult {
        let mut position = at;
        while is_space_char(self.at(position)) {
            position += 1;
        }
        (position > at).then(|| (Inlines::one(Inline::Space), position))
    }

    /// `\\` followed by one whitespace character (which it consumes).
    fn forced_break(&self, at: usize) -> InlineResult {
        if !self.starts_with(at, "\\\\") {
            return None;
        }
        let next = self.at(at + 2)?;
        super::uri::is_haskell_space(next).then(|| (Inlines::one(Inline::LineBreak), at + 3))
    }

    /// Delimited markup whose body is nested inline content; the body may not
    /// begin with whitespace or end with whitespace before the closer.
    fn styled(
        &mut self,
        construct: Construct,
        at: usize,
        open: &str,
        close: &'static str,
    ) -> InlineResult {
        if !self.starts_with(at, open) || self.find(at + open.len(), close).is_none() {
            return None;
        }
        self.memoized(construct, at, |parser| {
            let (content, end) = parser.delimited_inlines(at + open.chars().count(), close)?;
            let inline = match construct {
                Construct::Strong => Inline::Strong(content.0),
                Construct::Emph => Inline::Emph(content.0),
                Construct::Underline => Inline::Underline(content.0),
                Construct::Subscript => Inline::Subscript(content.0),
                Construct::Superscript => Inline::Superscript(content.0),
                Construct::Strikeout => Inline::Strikeout(content.0),
                Construct::Footnote => Inline::Note(vec![Block::Para(content.0)]),
                Construct::Monospace => {
                    let mut code = String::new();
                    stringify(&content.0, &mut code);
                    Inline::Code(Attr::empty(), code)
                }
                Construct::DoubleQuoted | Construct::SingleQuoted => return None,
            };
            Some((Inlines::one(inline), end))
        })
    }

    /// Pandoc's `many1Till` refuses an empty body: the closer may not follow
    /// the opener immediately.
    fn delimited_inlines(&mut self, start: usize, close: &str) -> InlineResult {
        if is_space_char(self.at(start)) {
            return None;
        }
        let mut content = Inlines::default();
        let mut position = start;
        loop {
            if self.starts_with(position, close) {
                return (position > start).then(|| (content, position + close.chars().count()));
            }
            if is_space_char(self.at(position)) {
                let (space, next) = self.whitespace(position)?;
                if self.starts_with(next, close) {
                    return None;
                }
                content.append(space);
                position = next;
            } else {
                let (inline, next) = self.nested_inline(position)?;
                content.append(inline);
                position = next;
            }
        }
    }

    fn nested_inline(&mut self, at: usize) -> InlineResult {
        if self.depth >= MAX_NESTING {
            return None;
        }
        self.depth += 1;
        let result = self.inline(at);
        self.depth -= 1;
        result
    }

    /// Characters up to the first occurrence of `close`, with the index
    /// after it.
    fn until(&self, start: usize, close: &'static str) -> Option<(String, usize)> {
        let end = self.find(start, close)?;
        Some((self.slice(start, end), end + close.chars().count()))
    }

    fn nowiki(&self, at: usize) -> InlineResult {
        if !self.starts_with(at, "<nowiki>") {
            return None;
        }
        let (content, end) = self.until(at + "<nowiki>".len(), "</nowiki>")?;
        Some((text(&content), end))
    }

    /// `%%literal%%`: unformatted text with the same whitespace rules as
    /// styled markup; newlines are not allowed.
    fn percent(&self, at: usize) -> InlineResult {
        if !self.starts_with(at, "%%") {
            return None;
        }
        let start = at + 2;
        if is_space_char(self.at(start)) {
            return None;
        }
        let mut position = start;
        loop {
            if self.starts_with(position, "%%") {
                return (position > start)
                    .then(|| (text(&self.slice(start, position)), position + 2));
            }
            let ch = self.at(position)?;
            if is_space_char(Some(ch)) {
                while is_space_char(self.at(position)) {
                    position += 1;
                }
                if self.starts_with(position, "%%") {
                    return None;
                }
            } else if is_space_or_newline(ch) {
                return None;
            } else {
                position += 1;
            }
        }
    }

    /// `open target|description close`: the raw target, the raw description
    /// (if a `|` was present), and the index after `close`.
    fn bracketed(
        &self,
        at: usize,
        open: &str,
        close: &'static str,
    ) -> Option<(String, Option<String>, usize)> {
        if !self.starts_with(at, open) {
            return None;
        }
        let start = at + 2;
        let position = self.marks.next_of(&self.chars, &["|", close], start)?;
        if position == start {
            return None;
        }
        if self.at(position) == Some('|') {
            let (description, end) = self.until(position + 1, close)?;
            let target = self.slice(start, position);
            Some((target, Some(description), end))
        } else {
            Some((self.slice(start, position), None, position + 2))
        }
    }

    /// An author description replaces the default label unless it is empty.
    fn label(description: Option<String>, default_label: String) -> Vec<Inline> {
        match description.filter(|description| !description.is_empty()) {
            Some(description) => text(&description).trimmed().0,
            None => vec![Inline::Str(default_label)],
        }
    }

    fn link(&self, at: usize) -> InlineResult {
        let (raw, description, end) = self.bracketed(at, "[[", "]]")?;
        let target = link_target(&raw);
        let link = Inline::Link(
            Attr::empty(),
            Self::label(description, target.default_label),
            Target {
                url: target.url,
                title: String::new(),
            },
        );
        Some((Inlines::one(link), end))
    }

    fn media(&self, at: usize) -> InlineResult {
        let (raw, description, end) = self.bracketed(at, "{{", "}}")?;
        let media = media_target(&raw);
        let label = Self::label(description, media.default_label);
        let target = Target {
            url: media.url,
            title: String::new(),
        };
        let inline = if media.link_only {
            Inline::Link(Attr::empty(), label, target)
        } else {
            let attr = Attr {
                identifier: String::new(),
                classes: media.classes,
                key_values: media.attributes,
            };
            Inline::Image(attr, label, target)
        };
        Some((Inlines::one(inline), end))
    }

    fn raw_inline(&self, at: usize, open: &str, close: &'static str, php: bool) -> InlineResult {
        if !self.starts_with(at, open) {
            return None;
        }
        let (content, end) = self.until(at + open.len(), close)?;
        let raw = if php {
            format!("<?php {content} ?>")
        } else {
            content
        };
        Some((Inlines::one(Inline::RawInline("html".into(), raw)), end))
    }

    /// A bare URI whose (escaped) last character is alphanumeric or `/`.
    fn bare_uri(&self, at: usize) -> InlineResult {
        let (label, url, end) = uri(&self.chars, at)?;
        let last = url.chars().next_back()?;
        if last != '/' && !is_alphanumeric(last) {
            return None;
        }
        Some((autolink(label, url), end))
    }

    fn angle_email(&self, at: usize) -> InlineResult {
        if self.at(at) != Some('<') {
            return None;
        }
        let (label, url, end) = email_address(&self.chars, at + 1)?;
        (self.at(end) == Some('>')).then(|| (autolink(label, url), end + 1))
    }

    fn macro_word(&self, at: usize) -> InlineResult {
        ["~~NOTOC~~", "~~NOCACHE~~"]
            .into_iter()
            .find(|word| self.starts_with(at, word))
            .map(|word| (Inlines::default(), at + word.len()))
    }

    /// A run of alphanumerics, or one character reference.
    fn word(&self, at: usize) -> InlineResult {
        let mut position = at;
        while self.at(position).is_some_and(is_alphanumeric) {
            position += 1;
        }
        if position > at {
            return Some((Inlines::str(self.slice(at, position)), position));
        }
        character_reference(&self.chars, at).map(|(decoded, end)| (Inlines::str(decoded), end))
    }

    fn symbol(&self, at: usize) -> InlineResult {
        let ch = self.at(at).filter(|ch| !is_space_or_newline(*ch))?;
        Some((Inlines::str(ch), at + 1))
    }

    /// The `tex_math_dollars` extension: `$inline$` and `$$display$$`. Neither
    /// kind crosses an empty line.
    fn dollar_math(&self, at: usize) -> InlineResult {
        if !self.dollar_math || self.at(at) != Some('$') {
            return None;
        }
        self.display_math(at).or_else(|| self.inline_math(at))
    }

    fn display_math(&self, at: usize) -> InlineResult {
        if !self.starts_with(at, "$$") {
            return None;
        }
        let start = at + 2;
        let mut end = start;
        while !self.starts_with(end, "$$") {
            end = self.math_unit(end)?;
        }
        (end > start).then(|| {
            let formula = self.slice(start, end).trim().to_owned();
            let math = Inline::Math(MathType::DisplayMath, formula);
            (Inlines::one(math), end + 2)
        })
    }

    fn inline_math(&self, at: usize) -> InlineResult {
        let start = at + 1;
        if self
            .at(start)
            .is_none_or(|first| first == '$' || is_space_or_newline(first))
        {
            return None;
        }
        let mut end = start;
        let mut after_space = false;
        while self.at(end) != Some('$') {
            after_space = self.at(end).is_some_and(is_space_or_newline);
            end = self.math_unit(end)?;
        }
        let closes = !after_space && !self.at(end + 1).is_some_and(|next| next.is_ascii_digit());
        closes.then(|| {
            let math = Inline::Math(MathType::InlineMath, self.slice(start, end));
            (Inlines::one(math), end + 1)
        })
    }

    /// End of the TeX unit at `at`: an escape, a comment with its line end, a
    /// balanced group or one character. Formulas do not cross an empty line.
    fn math_unit(&self, at: usize) -> Option<usize> {
        let mut open_groups = 0usize;
        let mut position = at;
        loop {
            position += match self.at(position)? {
                '\\' => {
                    self.at(position + 1)?;
                    2
                }
                '%' => {
                    let comment = self.chars[position..].iter();
                    comment.take_while(|character| **character != '\n').count()
                }
                '\n' if self.starts_empty_line(position + 1) => return None,
                '{' => {
                    open_groups += 1;
                    1
                }
                '}' => {
                    open_groups = open_groups.saturating_sub(1);
                    1
                }
                _ => 1,
            };
            if open_groups == 0 {
                return Some(position);
            }
        }
    }

    fn starts_empty_line(&self, at: usize) -> bool {
        let mut position = at;
        while is_space_char(self.at(position)) {
            position += 1;
        }
        self.at(position).is_none_or(|character| character == '\n')
    }

    /// The `smart` extension: quotes, apostrophes, dashes and ellipses.
    fn smart_punctuation(&mut self, at: usize) -> InlineResult {
        if !self.smart {
            return None;
        }
        match self.at(at)? {
            '"' => self
                .double_quoted(at)
                .or_else(|| Some((Inlines::str("\u{201d}"), at + 1))),
            '\'' | '\u{2019}' => self
                .single_quoted(at)
                .or_else(|| Some((Inlines::str("\u{2019}"), at + 1))),
            '-' if self.starts_with(at, "---") => Some((Inlines::str("\u{2014}"), at + 3)),
            '-' if self.starts_with(at, "--") => Some((Inlines::str("\u{2013}"), at + 2)),
            '.' if self.starts_with(at, "...") => Some((Inlines::str("\u{2026}"), at + 3)),
            _ => None,
        }
    }

    /// A quote may open anywhere (this reader never records the end of the
    /// last word) unless it is followed by whitespace or already open.
    fn quote_can_open(&self, at: usize, open: char, context: QuoteContext) -> bool {
        self.quote != context
            && self.at(at) == Some(open)
            && self.at(at + 1).is_some_and(|ch| !is_space_or_newline(ch))
    }

    fn double_quoted(&mut self, at: usize) -> InlineResult {
        if !self.quote_can_open(at, '"', QuoteContext::Double) {
            return None;
        }
        self.memoized(Construct::DoubleQuoted, at, |parser| {
            let outer = std::mem::replace(&mut parser.quote, QuoteContext::Double);
            let mut content = Inlines::default();
            let mut position = at + 1;
            let closed = loop {
                if parser.at(position) == Some('"') {
                    break Some(position + 1);
                }
                match parser.nested_inline(position) {
                    Some((inline, next)) => {
                        content.append(inline);
                        position = next;
                    }
                    None => break None,
                }
            };
            parser.quote = outer;
            Some(match closed {
                Some(end) => (
                    Inlines::one(Inline::Quoted(QuoteType::DoubleQuote, content.0)),
                    end,
                ),
                None => (Inlines::str("\u{201c}"), at + 1),
            })
        })
    }

    fn single_quoted(&mut self, at: usize) -> InlineResult {
        if !self.quote_can_open(at, '\'', QuoteContext::Single) {
            return None;
        }
        let ends_quote = |next: Option<char>| !next.is_some_and(is_alphanumeric);
        if !self
            .quote_closings
            .occurs_where(&self.chars, "'", at + 1, ends_quote)
        {
            return Some((Inlines::str("\u{2019}"), at + 1));
        }
        self.memoized(Construct::SingleQuoted, at, |parser| {
            let outer = std::mem::replace(&mut parser.quote, QuoteContext::Single);
            let mut content = Inlines::default();
            let mut position = at + 1;
            let closes = |parser: &Parser, position: usize| {
                parser.at(position) == Some('\'')
                    && !parser.at(position + 1).is_some_and(is_alphanumeric)
            };
            let closed = loop {
                if closes(parser, position) {
                    break (position > at + 1).then_some(position + 1);
                }
                match parser.nested_inline(position) {
                    Some((inline, next)) => {
                        content.append(inline);
                        position = next;
                    }
                    None => break None,
                }
            };
            parser.quote = outer;
            Some(match closed {
                Some(end) => (
                    Inlines::one(Inline::Quoted(QuoteType::SingleQuote, content.0)),
                    end,
                ),
                None => (Inlines::str("\u{2019}"), at + 1),
            })
        })
    }
}

fn autolink(label: String, url: String) -> Inlines {
    Inlines::one(Inline::Link(
        Attr::empty(),
        vec![Inline::Str(label)],
        Target {
            url,
            title: String::new(),
        },
    ))
}
