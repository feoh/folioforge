//! Jira wiki markup inline rules.
use super::dialect::{Flags, JiraInline, LinkKind, Parameter, Parser, Style};

/// Characters that end a plain string run.
const SPECIAL_CHARS: &str = " \t\n_+-*^~|[]{}(?!&\\:;";
/// Characters that are kept as literal one-character strings when no markup matches.
const SYMBOL_CHARS: &str = "_+-*^~|[]{}(?!&\\:;";
/// Closing macro tags that end any inline run, even mid-line.
const BLOCK_CLOSERS: [&str; 4] = ["{code}", "{noformat}", "{panel}", "{quote}"];
const AUTOLINK_SCHEMES: [&str; 6] = ["http", "https", "ftp", "irc", "news", "nntp"];
const LINK_SCHEMES: [&str; 7] = ["http", "https", "ftp", "irc", "news", "nntp", "file"];

/// Jira's textual icons and the Unicode text Pandoc substitutes for them.
const EMOJI: [(&str, &str); 23] = [
    (":)", "\u{1F642}"),
    (":(", "\u{1F641}"),
    (":P", "\u{1F61B}"),
    (":D", "\u{1F603}"),
    (";)", "\u{1F609}"),
    ("(y)", "\u{1F44D}"),
    ("(n)", "\u{1F44E}"),
    ("(i)", "\u{2139}"),
    ("(/)", "\u{2714}"),
    ("(x)", "\u{274C}"),
    ("(!)", "\u{2757}"),
    ("(+)", "\u{2795}"),
    ("(-)", "\u{2796}"),
    ("(?)", "\u{2753}"),
    ("(on)", "\u{1F4A1}"),
    ("(off)", "\u{1F319}"),
    ("(*)", "\u{2B50}"),
    ("(*r)", "\u{2B50}"),
    ("(*g)", "\u{2B50}"),
    ("(*b)", "\u{2B50}"),
    ("(*y)", "\u{2B50}"),
    ("(flag)", "\u{2691}"),
    ("(flagoff)", "\u{2690}"),
];

#[derive(Clone, Copy)]
enum Construct {
    Styled = 1,
    ForcedStyled,
    Monospaced,
    Citation,
    Link,
    ColorInline,
}

impl Construct {
    /// Whether the construct can begin with this character.
    fn opens_with(self, c: char) -> bool {
        match self {
            Self::Styled => Style::from_delimiter(c).is_some(),
            Self::ForcedStyled | Self::Monospaced | Self::ColorInline => c == '{',
            Self::Citation => c == '?',
            Self::Link => c == '[',
        }
    }
}

impl Parser {
    /// One inline element, or `None` where the current inline run ends.
    pub(super) fn inline(&mut self) -> Option<JiraInline> {
        if BLOCK_CLOSERS.iter().any(|closer| self.starts_with(closer)) {
            return None;
        }
        let c = self.peek()?;
        if c == ' ' || (c == '\t' && !self.preserve_tabs) {
            while self
                .peek()
                .is_some_and(|next| next == ' ' || (next == '\t' && !self.preserve_tabs))
            {
                self.pos += 1;
            }
            return Some(JiraInline::Space);
        }
        if let Some(emoji) = self.attempt(Self::emoji) {
            self.non_str_end = Some(self.pos);
            return Some(emoji);
        }
        if let Some(dash) = self.attempt(Self::dash) {
            return Some(dash);
        }
        if !self.flags.in_link
            && let Some(url) = self.attempt(Self::autolink)
        {
            self.non_str_end = Some(self.pos);
            return Some(JiraInline::AutoLink(url));
        }
        if !SPECIAL_CHARS.contains(c) || (c == '\t' && self.preserve_tabs) {
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|c| !SPECIAL_CHARS.contains(c) || (c == '\t' && self.preserve_tabs))
            {
                self.pos += 1;
            }
            return Some(JiraInline::Str(
                self.chars[start..self.pos].iter().collect(),
            ));
        }
        if let Some(linebreak) = self.attempt(Self::linebreak) {
            return Some(linebreak);
        }
        let constructs: [fn(&mut Self) -> Option<JiraInline>; 8] = [
            |p| p.memoized(Construct::Link, Self::link),
            Self::image,
            |p| p.memoized(Construct::Styled, Self::styled),
            |p| p.memoized(Construct::ForcedStyled, Self::forced_styled),
            |p| p.memoized(Construct::Citation, Self::citation),
            |p| p.memoized(Construct::Monospaced, Self::monospaced),
            Self::anchor,
            Self::entity,
        ];
        for construct in constructs {
            if let Some(inline) = self.attempt(construct) {
                return Some(inline);
            }
        }
        if let Some(color) = self.memoized(Construct::ColorInline, Self::color_inline) {
            return Some(color);
        }
        self.special_char()
    }

    /// Cache recursive inline attempts so failed delimiters cannot cause
    /// exponential backtracking. Below [`MAX_NESTING`](super::dialect::MAX_NESTING)
    /// an attempt is a pure function of position, construct and flags; beyond
    /// it, results computed at one depth are reused at others, which keeps
    /// hostile input polynomial at the cost of an approximate reading.
    fn memoized(
        &mut self,
        construct: Construct,
        parse: fn(&mut Self) -> Option<JiraInline>,
    ) -> Option<JiraInline> {
        // Only what can fail late is worth the memory.
        if !construct.opens_with(self.peek()?) {
            return None;
        }
        let key = (
            self.pos,
            construct as u8,
            self.flags,
            self.non_str_end == Some(self.pos),
        );
        if let Some(cached) = self.memo.get(&key) {
            return cached.clone().map(|(end, flags, inline)| {
                self.pos = end;
                self.flags = flags;
                *inline
            });
        }
        let result = self.nested(parse);
        self.memo.insert(
            key,
            result
                .clone()
                .map(|inline| (self.pos, self.flags, Box::new(inline))),
        );
        result
    }

    /// Whether `closing` occurs at or after `from`. With `flanking`, only
    /// occurrences that could close delimited text count: not after
    /// whitespace and not before an alphanumeric character.
    pub(super) fn closer_after(&mut self, closing: &str, from: usize, flanking: bool) -> bool {
        let chars = &self.chars;
        let positions = self
            .closers
            .entry((closing.to_owned(), flanking))
            .or_insert_with(|| {
                let pattern: Vec<char> = closing.chars().collect();
                (0..chars.len())
                    .filter(|&at| {
                        chars[at..].starts_with(&pattern)
                            && (!flanking
                                || (at > 0
                                    && !matches!(chars[at - 1], ' ' | '\t' | '\n')
                                    && !chars
                                        .get(at + pattern.len())
                                        .is_some_and(|c| c.is_alphanumeric())))
                    })
                    .collect()
            });
        positions.last().is_some_and(|&last| last >= from)
    }

    /// Whether the previous character is alphanumeric text. Icons and bare
    /// URLs do not count: markup may start right after them.
    fn previous_is_alphanumeric(&self) -> bool {
        self.non_str_end != Some(self.pos)
            && self
                .pos
                .checked_sub(1)
                .and_then(|index| self.chars.get(index))
                .is_some_and(|c| c.is_alphanumeric())
    }

    fn emoji(&mut self) -> Option<JiraInline> {
        let (text, unicode) = EMOJI.iter().find(|(text, _)| self.starts_with(text))?;
        self.pos += text.chars().count();
        if self.peek().is_some_and(char::is_alphanumeric) {
            return None;
        }
        Some(JiraInline::Emoji(unicode))
    }

    fn dash(&mut self) -> Option<JiraInline> {
        if self.previous_is_alphanumeric() {
            return None;
        }
        for (text, dash) in [("---", "\u{2014}"), ("--", "\u{2013}")] {
            if self.starts_with(text) && matches!(self.peek_at(text.len()), Some(' ' | '\t')) {
                self.pos += text.len();
                return Some(JiraInline::Str(dash.into()));
            }
        }
        None
    }

    fn autolink(&mut self) -> Option<String> {
        let start = self.pos;
        let mailto = self.eat("mailto:");
        if !mailto {
            let scheme = AUTOLINK_SCHEMES
                .iter()
                .find(|scheme| self.starts_with(&format!("{scheme}://")))?;
            self.pos += scheme.len() + "://".len();
        }
        let rest = self.pos;
        let accept = if mailto {
            is_address_char
        } else {
            is_autolink_char
        };
        while self.peek().is_some_and(accept) {
            self.pos += 1;
        }
        if mailto && self.pos == rest {
            return None;
        }
        Some(self.chars[start..self.pos].iter().collect())
    }

    fn scheme(&mut self) -> Option<String> {
        let start = self.pos;
        if !self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            self.pos += 1;
        }
        Some(self.chars[start..self.pos].iter().collect())
    }

    fn linebreak(&mut self) -> Option<JiraInline> {
        if self.flags.no_newlines {
            return None;
        }
        if self.starts_with("\\\\") && self.peek_at(2) != Some('\\') {
            self.pos += 2;
            return Some(JiraInline::Linebreak);
        }
        if self.peek() == Some('\n') && !self.ends_paragraph_at(self.pos + 1) {
            self.pos += 1;
            return Some(JiraInline::Linebreak);
        }
        None
    }

    fn link(&mut self) -> Option<JiraInline> {
        if self.flags.in_link || !self.eat_char('[') || !self.closer_after("]", self.pos, false) {
            return None;
        }
        self.with_flags(
            |flags| flags.in_link = true,
            |parser| {
                let after_bracket = parser.pos;
                let mut label = Vec::new();
                while let Some(inline) = parser.inline() {
                    label.push(inline);
                }
                let separator = parser.peek();
                if separator == Some('|') || separator == Some('^') {
                    parser.pos += 1;
                } else {
                    parser.pos = after_bracket;
                    label.clear();
                }
                let (kind, target) = match separator {
                    Some('^') => parser.attachment_target()?,
                    Some('|') => {
                        let (kind, target) = parser
                            .attempt(Self::email_target)
                            .or_else(|| parser.attempt(Self::user_target))
                            .or_else(|| parser.attempt(Self::anchor_target))
                            .or_else(|| parser.attempt(Self::url_target))?;
                        let kind = if kind == LinkKind::External && parser.eat("|smart-link") {
                            LinkKind::SmartLink
                        } else if kind == LinkKind::External && parser.eat("|smart-card") {
                            LinkKind::SmartCard
                        } else {
                            kind
                        };
                        (kind, target)
                    }
                    _ => parser
                        .attempt(Self::email_target)
                        .or_else(|| parser.attempt(Self::user_target))
                        .or_else(|| parser.attempt(Self::anchor_target))
                        .or_else(|| parser.attempt(Self::url_target))?,
                };
                parser.eat_char(']').then_some(JiraInline::Link {
                    kind,
                    label: label.into(),
                    target,
                })
            },
        )
    }

    fn target_text(&mut self, accept: impl Fn(char) -> bool) -> Option<String> {
        let start = self.pos;
        while self.peek().is_some_and(&accept) {
            self.pos += 1;
        }
        (self.pos > start).then(|| self.chars[start..self.pos].iter().collect())
    }

    fn email_target(&mut self) -> Option<(LinkKind, String)> {
        if !self.eat("mailto:") {
            return None;
        }
        let address = self.target_text(is_address_char)?;
        Some((LinkKind::Email, address))
    }

    fn attachment_target(&mut self) -> Option<(LinkKind, String)> {
        let name = self
            .target_text(|c| !c.is_control() && !matches!(c, '|' | ']' | '/' | ':' | ';' | '\\'))?;
        Some((LinkKind::Attachment, name))
    }

    fn user_target(&mut self) -> Option<(LinkKind, String)> {
        if !self.eat_char('~') {
            return None;
        }
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| !c.is_control() && !matches!(c, '|' | ']'))
        {
            self.pos += 1;
        }
        Some((LinkKind::User, self.chars[start..self.pos].iter().collect()))
    }

    fn anchor_target(&mut self) -> Option<(LinkKind, String)> {
        if self.peek() != Some('#') {
            return None;
        }
        let anchor = self.target_text(is_address_char)?;
        (anchor.chars().count() > 1).then_some((LinkKind::External, anchor))
    }

    fn url_target(&mut self) -> Option<(LinkKind, String)> {
        let start = self.pos;
        let scheme = self.scheme()?;
        if !LINK_SCHEMES.contains(&scheme.as_str()) || !self.eat("://") {
            return None;
        }
        while self
            .peek()
            .is_some_and(|c| (' '..='~').contains(&c) && !matches!(c, '|' | ']'))
        {
            self.pos += 1;
        }
        Some((
            LinkKind::External,
            self.chars[start..self.pos].iter().collect(),
        ))
    }

    fn image(&mut self) -> Option<JiraInline> {
        if !self.eat_char('!') || matches!(self.peek(), Some(' ' | '\t' | '\n')) {
            return None;
        }
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| !matches!(c, '\r' | '\t' | '\n' | '|' | ']' | '!'))
        {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let source = self.chars[start..self.pos].iter().collect();
        let mut parameters = Vec::new();
        if self.eat_char('|') {
            if self.eat("thumbnail") {
                parameters.push(Parameter {
                    key: "thumbnail".into(),
                    value: String::new(),
                });
            } else {
                while let Some(parameter) = self.attempt(Self::image_parameter) {
                    parameters.push(parameter);
                    let separator = self.pos;
                    if !self.eat_char(',') {
                        break;
                    }
                    while self.eat_char(' ') {}
                    if !self.peek().is_some_and(is_image_key_char) {
                        self.pos = separator;
                        break;
                    }
                }
            }
        }
        self.eat_char('!')
            .then_some(JiraInline::Image { parameters, source })
    }

    fn image_parameter(&mut self) -> Option<Parameter> {
        let key = self.target_text(is_image_key_char)?;
        if !self.eat_char('=') {
            return None;
        }
        let value = self.target_text(|c| {
            !matches!(
                c,
                ',' | '"' | '\'' | '\n' | '\r' | '|' | '{' | '}' | '=' | '!'
            )
        })?;
        Some(Parameter { key, value })
    }

    fn styled(&mut self) -> Option<JiraInline> {
        let delimiter = self.peek()?;
        let style = Style::from_delimiter(delimiter)?;
        let content = self.enclosed(&delimiter.to_string(), true)?;
        self.end_single_line_markup();
        Some(JiraInline::Styled(style, content.into()))
    }

    /// Like the reference parser, completing styled text clears the
    /// single-line restriction rather than restoring the enclosing value, so
    /// text after nested styling inside styled text may span lines.
    fn end_single_line_markup(&mut self) {
        self.flags.no_newlines = false;
    }

    fn forced_styled(&mut self) -> Option<JiraInline> {
        if self.peek() != Some('{') || self.peek_at(2) != Some('}') {
            return None;
        }
        let delimiter = self.peek_at(1)?;
        let style = Style::from_delimiter(delimiter)?;
        self.pos += 3;
        let closing = format!("{{{delimiter}}}");
        if !self.closer_after(&closing, self.pos, false) {
            return None;
        }
        let styled = self.with_flags(
            |flags| flags.no_newlines = true,
            |parser| {
                let mut content = Vec::new();
                while !parser.eat(&closing) {
                    content.push(parser.inline()?);
                }
                Some(JiraInline::Styled(style, content.into()))
            },
        )?;
        self.end_single_line_markup();
        Some(styled)
    }

    fn monospaced(&mut self) -> Option<JiraInline> {
        self.enclosed("{{", false)
            .map(|content| JiraInline::Monospaced(content.into()))
    }

    fn citation(&mut self) -> Option<JiraInline> {
        self.enclosed("??", false)
            .map(|content| JiraInline::Citation(content.into()))
    }

    /// Delimited inlines: the opening may not follow an alphanumeric or precede
    /// whitespace; a closing delimiter is one that does not follow whitespace or
    /// precede an alphanumeric. Content ends at the first closing delimiter and
    /// must not be empty.
    fn enclosed(&mut self, delimiter: &str, single_line: bool) -> Option<Vec<JiraInline>> {
        let closing = if delimiter == "{{" { "}}" } else { delimiter };
        if self.previous_is_alphanumeric() || !self.eat(delimiter) {
            return None;
        }
        if matches!(self.peek(), None | Some(' ' | '\t' | '\n')) {
            return None;
        }
        if !self.closer_after(closing, self.pos + 1, true) {
            return None;
        }
        let closing_len = closing.chars().count();
        self.with_flags(
            |flags: &mut Flags| flags.no_newlines |= single_line,
            |parser| {
                let mut content: Vec<JiraInline> = Vec::new();
                loop {
                    if parser.starts_with(closing)
                        && !matches!(parser.chars.get(parser.pos - 1), Some(' ' | '\t' | '\n'))
                        && !parser
                            .peek_at(closing_len)
                            .is_some_and(char::is_alphanumeric)
                    {
                        if content.is_empty() {
                            return None;
                        }
                        parser.pos += closing_len;
                        return Some(content);
                    }
                    content.push(parser.inline()?);
                }
            },
        )
    }

    fn anchor(&mut self) -> Option<JiraInline> {
        if !self.eat("{anchor:") {
            return None;
        }
        let start = self.pos;
        while self.peek() != Some('}') {
            if matches!(self.peek(), None | Some('\n')) {
                return None;
            }
            self.pos += 1;
        }
        let name = self.chars[start..self.pos]
            .iter()
            .filter(|c| **c != ' ')
            .collect();
        self.pos += 1;
        Some(JiraInline::Anchor(name))
    }

    fn entity(&mut self) -> Option<JiraInline> {
        if !self.eat_char('&') {
            return None;
        }
        let start = self.pos;
        if self.eat_char('#') {
            self.target_text(|c| c.is_ascii_digit())?;
        } else {
            self.target_text(char::is_alphabetic)?;
        }
        let name = self.chars[start..self.pos].iter().collect();
        self.eat_char(';').then_some(JiraInline::Entity(name))
    }

    fn color_inline(&mut self) -> Option<JiraInline> {
        if !self.eat("{color:") || !self.closer_after("{color}", self.pos, false) {
            return None;
        }
        let name = self.color_name()?;
        if !self.eat_char('}') {
            return None;
        }
        let mut content = Vec::new();
        while !self.eat("{color}") {
            content.push(self.inline()?);
        }
        Some(JiraInline::ColorInline(name, content.into()))
    }

    fn special_char(&mut self) -> Option<JiraInline> {
        let c = self.peek()?;
        if c == '\\'
            && let Some(escaped) = self.peek_at(1).filter(|c| is_punctuation(*c))
        {
            // An escaped icon code must be a complete icon; otherwise the
            // backslash stays literal.
            let icon = EMOJI
                .iter()
                .find(|(text, _)| self.starts_with_at(self.pos + 1, text));
            match icon {
                Some((text, _)) => {
                    let len = text.chars().count();
                    if !self.peek_at(1 + len).is_some_and(char::is_alphanumeric) {
                        self.pos += 1 + len;
                        return Some(JiraInline::Str((*text).to_owned()));
                    }
                }
                None => {
                    self.pos += 2;
                    return Some(JiraInline::SpecialChar(escaped));
                }
            }
        }
        let excluded = (c == '|' && (self.flags.in_table || self.flags.in_link))
            || (matches!(c, ']' | '^') && self.flags.in_link);
        if !SYMBOL_CHARS.contains(c) || excluded {
            return None;
        }
        self.pos += 1;
        Some(JiraInline::SpecialChar(c))
    }
}

fn is_address_char(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '|' | ']')
}

fn is_autolink_char(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '[' | ']' | '^' | '`' | '{' | '|' | '}')
}

fn is_image_key_char(c: char) -> bool {
    !matches!(
        c,
        ',' | '"' | '\'' | '\t' | '\n' | '\r' | ' ' | '|' | '{' | '}' | '=' | '!'
    )
}

/// Unicode punctuation (general category P*), limited to ASCII, Latin-1 and
/// the General Punctuation block.
fn is_punctuation(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation() && !"$+<=>^`|~".contains(c);
    }
    matches!(
        c,
        '\u{A1}' | '\u{A7}' | '\u{AB}' | '\u{B6}' | '\u{B7}' | '\u{BB}' | '\u{BF}'
            | '\u{2010}'..='\u{2027}'
            | '\u{2030}'..='\u{2043}'
            | '\u{2045}'..='\u{2051}'
            | '\u{2053}'..='\u{205E}'
            | '\u{3001}'..='\u{3003}'
            | '\u{3008}'..='\u{3011}'
            | '\u{3014}'..='\u{301F}'
    )
}
