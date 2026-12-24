//! CommonMark inline parsing with the spec's delimiter-run and bracket algorithms.
//!
//! Text is accumulated as raw strings and converted at the end the way Pandoc's
//! builder does: whitespace runs become `Space`/`SoftBreak`, adjacent `Str`s merge.
use super::Extensions;
use super::attributes::{
    append_attributes, parse_attributes, parse_raw_attribute, prepend_attributes,
};
use super::emoji::EMOJI;
use super::scan::{
    LinkRefDefinition, autolink, decode_entity, footnote_label, inline_html, is_ascii_punctuation,
    is_punctuation, is_unicode_whitespace, normalize_label, parse_link_destination,
    parse_link_label, parse_link_title,
};
use crate::repetition;
use folio_core::model::{Attr, Block, Inline, MathType, QuoteType, Target};
use std::cell::Cell;
use std::collections::HashMap;

pub(super) struct InlineContext<'a> {
    pub ext: &'a Extensions,
    pub references: &'a HashMap<String, LinkRefDefinition>,
    pub footnotes: &'a HashMap<String, Vec<Block>>,
    pub link_base: Option<&'a str>,
    /// Set when inline wrappers nest deeper than [`MAX_INLINE_DEPTH`].
    pub depth_exceeded: Cell<bool>,
}

#[derive(Debug)]
struct Delimiter {
    ch: char,
    count: usize,
    original: usize,
    can_open: bool,
    can_close: bool,
    sequence: usize,
}

#[derive(Debug)]
enum Piece {
    Text(String),
    /// `[` or `![` kept separate so a matched link can remove it.
    Bracket(&'static str),
    Delimiter(Delimiter),
    /// A leaf inline, or one whose children never nest further (code, notes, autolinks).
    Node(Inline),
    /// Emphasis, a link or an image built from pieces, with its wrapper nesting depth.
    Nested(Inline, usize),
    /// `{…}` from the `attributes` extension; applies to the preceding inline.
    Attributes(Attr),
}

struct Bracket {
    piece: usize,
    image: bool,
    active: bool,
    text_start: usize,
}

struct InlineParser<'a, 'c> {
    ctx: &'c InlineContext<'c>,
    src: &'a str,
    pos: usize,
    pieces: Vec<Piece>,
    brackets: Vec<Bracket>,
    next_sequence: usize,
    /// Terminators (`-->`, `?>`, `]]>`) known to be absent from the rest of the text.
    missing_html_terminators: [bool; 3],
    next_wikilink_bracket: usize,
}

pub(super) fn parse_inlines(text: &str, ctx: &InlineContext<'_>) -> Vec<Inline> {
    let text = text
        .trim_start_matches([' ', '\t', '\n'])
        .trim_end_matches([' ', '\t', '\n']);
    let mut parser = InlineParser {
        ctx,
        src: text,
        pos: 0,
        pieces: Vec::new(),
        brackets: Vec::new(),
        next_sequence: 0,
        missing_html_terminators: [false; 3],
        next_wikilink_bracket: 0,
    };
    parser.run();
    resolve_pieces(parser.pieces, ctx).0
}

impl InlineParser<'_, '_> {
    fn rest(&self) -> &str {
        &self.src[self.pos..]
    }

    fn peek_char(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn char_before(&self, pos: usize) -> Option<char> {
        self.src[..pos].chars().next_back()
    }

    fn push_text(&mut self, text: &str) {
        if let Some(Piece::Text(last)) = self.pieces.last_mut() {
            last.push_str(text);
        } else {
            self.pieces.push(Piece::Text(text.to_owned()));
        }
    }

    /// Text from an escape or entity. Pandoc's parser yields it as its own text node,
    /// which bounds email autolinks and inline attribute targets; the boundary is
    /// marked with NUL, which cannot occur in block text (NUL becomes U+FFFD).
    fn push_separate_text(&mut self, text: &str) {
        self.push_text(&format!("{SEGMENT}{text}{SEGMENT}"));
    }

    fn run(&mut self) {
        while let Some(ch) = self.peek_char() {
            match ch {
                '\n' => self.newline(),
                '\\' => self.backslash(),
                '`' => self.code_span(),
                '*' | '_' => self.delimiter_run(ch),
                '~' if self.ctx.ext.strikeout || self.ctx.ext.subscript => {
                    self.delimiter_run(ch);
                }
                '^' if self.ctx.ext.superscript => self.delimiter_run(ch),
                '\'' | '"' if self.ctx.ext.smart => self.delimiter_run(ch),
                '[' | '!' if self.try_wikilink() => {}
                '[' => self.open_bracket(),
                '{' if self.ctx.ext.attributes => {
                    if let Some((attr, consumed)) = parse_attributes(self.rest()) {
                        self.pieces.push(Piece::Attributes(attr));
                        self.pos += consumed;
                    } else {
                        self.push_text("{");
                        self.pos += 1;
                    }
                }
                '!' if self.rest().starts_with("![") => {
                    self.pieces.push(Piece::Bracket("!["));
                    self.brackets.push(Bracket {
                        piece: self.pieces.len() - 1,
                        image: true,
                        active: true,
                        text_start: self.pos + 2,
                    });
                    self.pos += 2;
                }
                ']' => self.close_bracket(),
                '<' => self.angle(),
                '&' => {
                    if let Some((decoded, consumed)) = decode_entity(self.rest()) {
                        self.push_separate_text(&decoded);
                        self.pos += consumed;
                    } else {
                        self.push_text("&");
                        self.pos += 1;
                    }
                }
                '$' if self.ctx.ext.tex_math_dollars => self.math(),
                ':' if self.ctx.ext.emoji => {
                    if !self.emoji() {
                        self.push_text(":");
                        self.pos += 1;
                    }
                }
                '-' if self.ctx.ext.smart => self.dashes(),
                '.' if self.ctx.ext.smart && self.rest().starts_with("...") => {
                    self.push_text("\u{2026}");
                    self.pos += 3;
                }
                _ => {
                    if self.ctx.ext.autolink_bare_uris
                        && ch.is_alphanumeric()
                        && let Some((label, url, consumed)) =
                            bare_autolink(self.rest(), self.char_before(self.pos))
                    {
                        self.pieces.push(Piece::Node(Inline::Link(
                            Attr::empty(),
                            vec![Inline::Str(label)],
                            Target {
                                url,
                                title: String::new(),
                            },
                        )));
                        self.pos += consumed;
                        continue;
                    }
                    let mut buffer = [0; 4];
                    self.push_text(ch.encode_utf8(&mut buffer));
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn skip_line_start_spaces(&mut self) {
        let rest = self.rest();
        self.pos += rest.len() - rest.trim_start_matches([' ', '\t']).len();
    }

    fn newline(&mut self) {
        let mut hard = false;
        if let Some(Piece::Text(text)) = self.pieces.last_mut() {
            let trimmed = text.trim_end_matches(' ').len();
            hard = text.len() - trimmed >= 2;
            text.truncate(trimmed);
        }
        self.pieces
            .push(Piece::Node(if hard || self.ctx.ext.hard_line_breaks {
                Inline::LineBreak
            } else {
                Inline::SoftBreak
            }));
        self.pos += 1;
        self.skip_line_start_spaces();
    }

    fn backslash(&mut self) {
        match self.src[self.pos + 1..].chars().next() {
            Some('\n') => {
                self.pieces.push(Piece::Node(Inline::LineBreak));
                self.pos += 2;
                self.skip_line_start_spaces();
            }
            Some(next) if is_ascii_punctuation(next) => {
                let mut buffer = [0; 4];
                self.push_separate_text(next.encode_utf8(&mut buffer));
                self.pos += 2;
            }
            _ => {
                self.push_text("\\");
                self.pos += 1;
            }
        }
    }

    fn code_span(&mut self) {
        let run = backtick_run(self.rest());
        let start = self.pos + run;
        let mut search = start;
        while let Some(offset) = self.src[search..].find('`') {
            let candidate = search + offset;
            let length = backtick_run(&self.src[candidate..]);
            if length == run {
                let content = self.src[start..candidate]
                    .split('\n')
                    .enumerate()
                    .map(|(index, line)| {
                        if index > 0 {
                            line.trim_start_matches(' ')
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let content = if content.len() >= 2
                    && content.starts_with(' ')
                    && content.ends_with(' ')
                    && !content.bytes().all(|byte| byte == b' ')
                {
                    content[1..content.len() - 1].to_owned()
                } else {
                    content
                };
                self.pos = candidate + run;
                if self.ctx.ext.raw_attribute
                    && let Some((format, consumed)) = parse_raw_attribute(self.rest())
                {
                    self.pieces
                        .push(Piece::Node(Inline::RawInline(format, content)));
                    self.pos += consumed;
                } else {
                    self.pieces
                        .push(Piece::Node(Inline::Code(Attr::empty(), content)));
                }
                return;
            }
            search = candidate + length;
        }
        let ticks = "`".repeat(run);
        self.push_text(&ticks);
        self.pos += run;
    }

    fn delimiter_run(&mut self, ch: char) {
        let count = self.rest().chars().take_while(|next| *next == ch).count();
        let before = self.char_before(self.pos);
        let after = self.src[self.pos + count..].chars().next();
        let before_space = before.is_none_or(is_unicode_whitespace);
        let after_space = after.is_none_or(is_unicode_whitespace);
        let before_punct = before.is_some_and(is_punctuation);
        let after_punct = after.is_some_and(is_punctuation);
        let left = !after_space && (!after_punct || before_space || before_punct);
        let right = !before_space && (!before_punct || after_space || after_punct);
        let intraword = !matches!(ch, '_' | '\'' | '"');
        // Pandoc's `~` and `^` runs only look at adjacent whitespace, so `a^(b)^`
        // and `[^n] [^n]` form superscripts.
        let (can_open, can_close) = if matches!(ch, '~' | '^') {
            (!after_space, !before_space)
        } else if intraword {
            (left, right)
        } else {
            (
                left && (!right || before_punct),
                right && (!left || after_punct),
            )
        };
        self.pos += count;
        if !can_open && !can_close {
            let literal = literal_delimiter(ch, count);
            self.push_text(&literal);
            return;
        }
        self.pieces.push(Piece::Delimiter(Delimiter {
            ch,
            count,
            original: count,
            can_open,
            can_close,
            sequence: self.next_sequence,
        }));
        self.next_sequence += 1;
    }

    fn try_wikilink(&mut self) -> bool {
        let ext = self.ctx.ext;
        if !ext.wikilinks_title_after_pipe && !ext.wikilinks_title_before_pipe {
            return false;
        }
        let bang = self.rest().starts_with('!');
        let start = self.pos + usize::from(bang);
        let Some(body) = self.src[start..].strip_prefix("[[") else {
            return false;
        };
        if body.starts_with('[') {
            return false;
        }
        let start = start + 2;
        // Cache the first closing bracket, including a failed search, so
        // overlapping unclosed openers don't repeatedly scan the suffix.
        if self.next_wikilink_bracket < start {
            self.next_wikilink_bracket = body.find(']').map_or(self.src.len(), |n| start + n);
        }
        let end = self.next_wikilink_bracket;
        if !self.src[end..].starts_with("]]") {
            return false;
        }
        let content = &self.src[start..end];
        let (target, label) = match content.split_once('|') {
            Some((left, right)) if ext.wikilinks_title_after_pipe => (left, right),
            Some((left, right)) => (right, left),
            None => (content, content),
        };
        let target = decode_wikilink_entities(target);
        let label = decode_wikilink_entities(label);
        let mut inlines = Vec::new();
        push_text_inlines(&mut inlines, label.trim());
        if bang {
            self.push_text("!");
        }
        self.pieces.push(Piece::Node(Inline::Link(
            Attr {
                classes: vec!["wikilink".into()],
                ..Attr::empty()
            },
            inlines,
            Target {
                url: target.trim().to_owned(),
                title: String::new(),
            },
        )));
        self.pos = end + 2;
        true
    }

    fn open_bracket(&mut self) {
        if self.ctx.ext.footnotes
            && let Some((label, length)) = footnote_label(self.rest())
            && let Some(blocks) = self.ctx.footnotes.get(&normalize_label(label))
            && let Some(blocks) = repetition::copy(blocks)
        {
            self.pieces.push(Piece::Node(Inline::Note(blocks)));
            self.pos += length;
            return;
        }
        self.pieces.push(Piece::Bracket("["));
        self.brackets.push(Bracket {
            piece: self.pieces.len() - 1,
            image: false,
            active: true,
            text_start: self.pos + 1,
        });
        self.pos += 1;
    }

    fn close_bracket(&mut self) {
        let Some(bracket) = self.brackets.last() else {
            self.push_text("]");
            self.pos += 1;
            return;
        };
        if !bracket.active {
            self.brackets.pop();
            self.push_text("]");
            self.pos += 1;
            return;
        }
        let after = self.pos + 1;
        let inline_target = self.inline_target(after);
        // `[text]{attributes}` is a span unless an inline `(…)` target follows; it
        // takes precedence over reference links. After `!` the `!` stays literal.
        if inline_target.is_none()
            && self.ctx.ext.bracketed_spans
            && let Some((attr, consumed)) = parse_attributes(&self.src[after..])
        {
            let bracket = self.brackets.pop().expect("bracket checked above");
            let content = self.pieces.split_off(bracket.piece + 1);
            self.pieces.pop();
            if bracket.image {
                self.push_text("!");
            }
            let (inlines, depth) = resolve_pieces(content, self.ctx);
            self.pieces
                .push(self.nested(Inline::Span(attr, inlines), depth));
            self.pos = after + consumed;
            return;
        }
        let Some((mut target, attr, end)) = inline_target
            .map(|(target, end)| (target, Attr::empty(), end))
            .or_else(|| self.reference_target(bracket.text_start))
        else {
            self.brackets.pop();
            self.push_text("]");
            self.pos += 1;
            return;
        };
        let bracket = self.brackets.pop().expect("bracket checked above");
        let content = self.pieces.split_off(bracket.piece + 1);
        self.pieces.pop();
        let (inlines, depth) = resolve_pieces(content, self.ctx);
        if let Some(directory) = self.ctx.link_base {
            super::scan::rebase_target(directory, &mut target.url);
        }
        self.pieces.push(self.nested(
            if bracket.image {
                Inline::Image(attr, inlines, target)
            } else {
                Inline::Link(attr, inlines, target)
            },
            depth,
        ));
        if !bracket.image {
            for earlier in &mut self.brackets {
                if !earlier.image {
                    earlier.active = false;
                }
            }
        }
        self.pos = end;
    }

    /// Wrap a container built from pieces nested `depth` deep, enforcing the limit.
    fn nested(&self, inline: Inline, depth: usize) -> Piece {
        if depth >= MAX_INLINE_DEPTH {
            self.ctx.depth_exceeded.set(true);
            Piece::Node(Inline::Str(String::new()))
        } else {
            Piece::Nested(inline, depth + 1)
        }
    }

    /// Resolve a full, collapsed or shortcut reference after `]`.
    fn reference_target(&self, text_start: usize) -> Option<(Target, Attr, usize)> {
        let after = self.pos + 1;
        let rest = &self.src[after..];
        let (label, end) = if let Some((label, consumed)) = parse_link_label(rest) {
            (label, after + consumed)
        } else {
            let end = if rest.starts_with("[]") {
                after + 2
            } else {
                after
            };
            let label = &self.src[text_start..self.pos];
            if label.len() > 999 || label.trim().is_empty() {
                return None;
            }
            (label, end)
        };
        let definition = self.ctx.references.get(&normalize_label(label))?;
        let (attr, end) = if self.ctx.ext.attributes
            && let Some((mut attr, length)) = parse_attributes(&self.src[end..])
        {
            append_attributes(&mut attr, repetition::copy(&definition.attr)?);
            (attr, end + length)
        } else {
            (repetition::copy(&definition.attr)?, end)
        };
        Some((
            Target {
                url: repetition::copy(&definition.url)?,
                title: repetition::copy(&definition.title)?,
            },
            attr,
            end,
        ))
    }

    fn inline_target(&self, after: usize) -> Option<(Target, usize)> {
        if self.src.as_bytes().get(after) != Some(&b'(') {
            return None;
        }
        let mut index = after + 1;
        index += skip_whitespace(&self.src[index..]);
        let mut url = String::new();
        if self.src.as_bytes().get(index) != Some(&b')') {
            let (destination, consumed) = parse_link_destination(&self.src[index..])?;
            url = destination;
            index += consumed;
        }
        let whitespace = skip_whitespace(&self.src[index..]);
        let mut title = String::new();
        if whitespace > 0
            && let Some((parsed, consumed)) = parse_link_title(&self.src[index + whitespace..])
        {
            title = parsed;
            index += whitespace + consumed;
            index += skip_whitespace(&self.src[index..]);
        } else if url.is_empty() {
            index += whitespace;
        }
        // Without a title, the reference accepts no blanks before the `)`.
        if self.src.as_bytes().get(index) != Some(&b')') {
            return None;
        }
        Some((Target { url, title }, index + 1))
    }

    fn angle(&mut self) {
        if let Some((label, url, consumed)) = autolink(self.rest()) {
            self.pieces.push(Piece::Node(Inline::Link(
                Attr::empty(),
                vec![Inline::Str(label)],
                Target {
                    url,
                    title: String::new(),
                },
            )));
            self.pos += consumed;
            return;
        }
        // Once a comment, processing instruction or CDATA section fails to find its
        // terminator, later ones cannot find it either; skip the rescan.
        let rest = self.rest();
        let searched_construct = if rest.starts_with("<!--")
            && !rest[4..].starts_with('>')
            && !rest[4..].starts_with("->")
        {
            Some(0)
        } else if rest.starts_with("<?") {
            Some(1)
        } else if rest.starts_with("<![CDATA[") {
            Some(2)
        } else {
            None
        };
        let known_unterminated =
            searched_construct.is_some_and(|kind| self.missing_html_terminators[kind]);
        let html = (!known_unterminated)
            .then(|| inline_html(self.rest()))
            .flatten();
        if html.is_none()
            && let Some(kind) = searched_construct
        {
            self.missing_html_terminators[kind] = true;
        }
        if let Some(length) = html {
            let raw = self.rest()[..length].to_owned();
            self.pieces
                .push(Piece::Node(Inline::RawInline("html".into(), raw)));
            self.pos += length;
            return;
        }
        self.push_text("<");
        self.pos += 1;
    }

    /// `:alias:` with a known alias becomes Pandoc's emoji span.
    fn emoji(&mut self) -> bool {
        let rest = &self.rest()[1..];
        let length = rest
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-'))
            .count();
        if length == 0 || rest.as_bytes().get(length) != Some(&b':') {
            return false;
        }
        let alias = &rest[..length];
        let Ok(index) = EMOJI.binary_search_by(|(candidate, _)| (*candidate).cmp(alias)) else {
            return false;
        };
        self.pieces.push(Piece::Node(Inline::Span(
            Attr {
                identifier: String::new(),
                classes: vec!["emoji".into()],
                key_values: vec![("data-emoji".into(), alias.to_owned())],
            },
            vec![Inline::Str(EMOJI[index].1.to_owned())],
        )));
        self.pos += 1 + length + 1;
        true
    }

    fn math(&mut self) {
        let rest = self.rest();
        if let Some(body) = rest.strip_prefix("$$")
            && let Some(end) = display_math_end(body)
        {
            let content = body[..end].to_owned();
            self.pieces
                .push(Piece::Node(Inline::Math(MathType::DisplayMath, content)));
            self.pos += 2 + end + 2;
            return;
        }
        if let Some(end) = inline_math_end(&rest[1..]) {
            let mut content = rest[1..1 + end].to_owned();
            if self.ctx.ext.tex_math_gfm {
                content = strip_gfm_math_ticks(&content);
            }
            self.pieces
                .push(Piece::Node(Inline::Math(MathType::InlineMath, content)));
            self.pos += 1 + end + 1;
            return;
        }
        self.push_text("$");
        self.pos += 1;
    }

    fn dashes(&mut self) {
        let count = self.rest().bytes().take_while(|byte| *byte == b'-').count();
        self.pos += count;
        if count == 1 {
            self.push_text("-");
            return;
        }
        let (em, en) = match count % 3 {
            0 => (count / 3, 0),
            // One kind of dash is enough for these.
            _ if count % 2 == 0 => (0, count / 2),
            1 => (count / 3 - 1, 2),
            _ => (count / 3, 1),
        };
        let mut text = "\u{2014}".repeat(em);
        text.push_str(&"\u{2013}".repeat(en));
        self.push_text(&text);
    }
}

fn skip_whitespace(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t', '\n']).len()
}

fn backtick_run(text: &str) -> usize {
    text.bytes().take_while(|byte| *byte == b'`').count()
}

/// Pandoc's `tex_math_gfm` turns ``$`…`$`` into the math between the backticks.
fn strip_gfm_math_ticks(content: &str) -> String {
    let ticks = backtick_run(content);
    if ticks == 0 {
        return content.to_owned();
    }
    let (opening, rest) = content.split_at(ticks);
    match rest.strip_suffix(opening) {
        Some(middle) if !middle.is_empty() && !middle.ends_with('`') => middle.to_owned(),
        _ => content.to_owned(),
    }
}

fn inline_math_end(body: &str) -> Option<usize> {
    if body.chars().next().is_none_or(char::is_whitespace) {
        return None;
    }
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 1 + body[index + 1..].chars().next().map_or(0, char::len_utf8),
            b'{' if depth == 0 && !may_close(&body[index..]) => return None,
            b'{' => {
                depth += 1;
                index += 1;
            }
            b'}' => {
                depth = depth.checked_sub(1)?;
                index += 1;
            }
            b'$' if depth == 0 => {
                let before = body[..index].chars().next_back();
                if index == 0 || before.is_some_and(char::is_whitespace) {
                    return None;
                }
                if bytes.get(index + 1).is_some_and(u8::is_ascii_digit) {
                    return None;
                }
                return Some(index);
            }
            _ => index += 1,
        }
    }
    None
}

/// Whether the group that opens here can close. Formulas are tried from each
/// `$`, so do not look for the end of one inside an open group.
fn may_close(group: &str) -> bool {
    group.contains('}')
}

fn display_math_end(body: &str) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 1 + body[index + 1..].chars().next().map_or(0, char::len_utf8),
            b'{' if depth == 0 && !may_close(&body[index..]) => return None,
            b'{' => {
                depth += 1;
                index += 1;
            }
            b'}' => {
                depth = depth.checked_sub(1)?;
                index += 1;
            }
            b'$' if depth == 0 && bytes.get(index + 1) == Some(&b'$') => return Some(index),
            _ => index += 1,
        }
    }
    None
}

/// GFM extended `www.`, `http(s)://` and `ftp://` autolinks; they must follow a line
/// start, whitespace or one of `*_~([`. Email autolinks are found at `@`.
fn bare_autolink(text: &str, before: Option<char>) -> Option<(String, String, usize)> {
    if before.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let url_allowed =
        before.is_none_or(|ch| ch.is_whitespace() || matches!(ch, '*' | '_' | '~' | '(' | '['));
    let (prefix_len, url_prefix) = if !url_allowed {
        return None;
    } else if text.starts_with("http://") {
        (7, "")
    } else if text.starts_with("https://") {
        (8, "")
    } else if text.starts_with("ftp://") {
        (6, "")
    } else if text.starts_with("www.") {
        (0, "http://")
    } else {
        return None;
    };
    let domain = domain_length(&text[prefix_len..])?;
    let mut end = prefix_len + domain;
    // The path ends at whitespace, `<`, or a `]` with no `[` open.
    let mut brackets = 0usize;
    end += text[end..]
        .find(|ch: char| match ch {
            '[' => {
                brackets += 1;
                false
            }
            ']' if brackets > 0 => {
                brackets -= 1;
                false
            }
            ']' | '<' => true,
            _ => ch.is_whitespace(),
        })
        .unwrap_or(text.len() - end);
    let mut label = &text[..end];
    loop {
        if let Some(stripped) =
            label.strip_suffix(['?', '!', '.', ',', ':', '*', '_', '~', '\'', '"'])
        {
            label = stripped;
        } else if label.ends_with(')') && label.matches('(').count() < label.matches(')').count() {
            label = &label[..label.len() - 1];
        } else if let Some(stripped) = label.strip_suffix(';')
            && let Some(amp) = stripped.rfind('&')
            && stripped.len() > amp + 1
            && stripped[amp + 1..]
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric())
        {
            label = &label[..amp];
        } else {
            break;
        }
    }
    if label.len() <= prefix_len || domain_length(&label[prefix_len..]).is_none() {
        return None;
    }
    Some((
        label.to_owned(),
        format!("{url_prefix}{label}"),
        label.len(),
    ))
}

/// Length of a domain with at least two dot-separated parts of word chars, `-` or `_`.
fn domain_length(text: &str) -> Option<usize> {
    let part = |text: &str| {
        text.char_indices()
            .find(|(_, ch)| !(ch.is_alphanumeric() || matches!(ch, '-' | '_')))
            .map_or(text.len(), |(index, _)| index)
    };
    let mut end = part(text);
    if end == 0 {
        return None;
    }
    let mut parts = 1;
    while text[end..].starts_with('.') {
        let next = part(&text[end + 1..]);
        if next == 0 {
            break;
        }
        end += 1 + next;
        parts += 1;
    }
    (parts >= 2).then_some(end)
}

fn literal_delimiter(ch: char, count: usize) -> String {
    let fallback = match ch {
        '\'' => '\u{2019}',
        '"' => '\u{201c}',
        other => other,
    };
    std::iter::repeat_n(fallback, count).collect()
}

fn match_length(ext: &Extensions, ch: char, opener: usize, closer: usize) -> Option<usize> {
    let (single, double) = match ch {
        '*' | '_' => (true, true),
        '~' => (ext.subscript, ext.strikeout),
        '^' => (true, false),
        _ => (true, false),
    };
    if double && opener >= 2 && closer >= 2 {
        Some(2)
    } else if single {
        Some(1)
    } else {
        None
    }
}

fn wrap(ch: char, length: usize, inlines: Vec<Inline>) -> Inline {
    match (ch, length) {
        ('*' | '_', 1) => Inline::Emph(inlines),
        ('*' | '_', _) => Inline::Strong(inlines),
        ('~', 1) => Inline::Subscript(inlines),
        ('~', _) => Inline::Strikeout(inlines),
        ('^', _) => Inline::Superscript(inlines),
        ('\'', _) => Inline::Quoted(QuoteType::SingleQuote, inlines),
        _ => Inline::Quoted(QuoteType::DoubleQuote, inlines),
    }
}

/// Wrappers nested deeper than this are rejected so no reader output can exhaust the stack.
pub(super) const MAX_INLINE_DEPTH: usize = 512;
const NIL: usize = usize::MAX;
const SEGMENT: char = '\0';

/// The spec's `process emphasis` procedure, run over a doubly linked list of pieces
/// and a separate delimiter list so matching stays linear in the input size.
fn resolve_pieces(pieces: Vec<Piece>, ctx: &InlineContext<'_>) -> (Vec<Inline>, usize) {
    let count = pieces.len();
    let mut slots: Vec<Option<Piece>> = pieces.into_iter().map(Some).collect();
    let mut next: Vec<usize> = (1..=count)
        .map(|index| if index == count { NIL } else { index })
        .collect();
    let mut prev: Vec<usize> = (0..count)
        .map(|index| index.checked_sub(1).unwrap_or(NIL))
        .collect();
    let mut head = if count == 0 { NIL } else { 0 };
    let delimiters: Vec<usize> = (0..count)
        .filter(|index| matches!(slots[*index], Some(Piece::Delimiter(_))))
        .collect();
    let mut delimiter_next = vec![NIL; count];
    let mut delimiter_prev = vec![NIL; count];
    for pair in delimiters.windows(2) {
        delimiter_next[pair[0]] = pair[1];
        delimiter_prev[pair[1]] = pair[0];
    }
    let delimiter = |slots: &[Option<Piece>],
                     index: usize|
     -> Option<(char, usize, usize, bool, bool, usize)> {
        match &slots[index] {
            Some(Piece::Delimiter(delimiter)) => Some((
                delimiter.ch,
                delimiter.count,
                delimiter.original,
                delimiter.can_open,
                delimiter.can_close,
                delimiter.sequence,
            )),
            _ => None,
        }
    };
    let mut openers_bottom: HashMap<(char, bool, usize), usize> = HashMap::new();
    let mut closer = delimiters.first().copied().unwrap_or(NIL);
    while closer != NIL {
        let (ch, closer_count, closer_original, closer_can_open, closer_can_close, closer_sequence) =
            delimiter(&slots, closer).expect("delimiter list holds delimiters");
        if !closer_can_close {
            closer = delimiter_next[closer];
            continue;
        }
        let key = (ch, closer_can_open, closer_original % 3);
        let floor = openers_bottom.get(&key).copied();
        let mut found = None;
        let mut opener = delimiter_prev[closer];
        while opener != NIL {
            let (
                opener_ch,
                opener_count,
                opener_original,
                opener_can_open,
                opener_can_close,
                opener_sequence,
            ) = delimiter(&slots, opener).expect("delimiter list holds delimiters");
            if floor.is_some_and(|floor| opener_sequence < floor) {
                break;
            }
            let odd_match = (opener_can_close || closer_can_open)
                && (opener_original + closer_original) % 3 == 0
                && !(opener_original % 3 == 0 && closer_original % 3 == 0);
            if opener_ch == ch
                && opener_can_open
                && !odd_match
                && let Some(length) = match_length(ctx.ext, ch, opener_count, closer_count)
            {
                found = Some((opener, length));
                break;
            }
            opener = delimiter_prev[opener];
        }
        let Some((opener, length)) = found else {
            openers_bottom.insert(key, closer_sequence);
            let following = delimiter_next[closer];
            if !closer_can_open {
                slots[closer] = Some(Piece::Text(literal_delimiter(ch, closer_count)));
                unlink(&mut delimiter_next, &mut delimiter_prev, None, closer);
            }
            closer = following;
            continue;
        };
        // Delimiters between the opener and closer can no longer match anything.
        delimiter_next[opener] = closer;
        delimiter_prev[closer] = opener;
        let mut inner = Vec::new();
        let mut cursor = next[opener];
        while cursor != closer {
            inner.push(slots[cursor].take().expect("linked pieces are present"));
            cursor = next[cursor];
        }
        let (inlines, depth) = pieces_to_inlines(inner, ctx.ext.autolink_bare_uris);
        let node = if depth >= MAX_INLINE_DEPTH {
            ctx.depth_exceeded.set(true);
            Piece::Node(Inline::Str(String::new()))
        } else {
            Piece::Nested(wrap(ch, length, inlines), depth + 1)
        };
        let node_index = slots.len();
        slots.push(Some(node));
        next.push(closer);
        prev.push(opener);
        delimiter_next.push(NIL);
        delimiter_prev.push(NIL);
        next[opener] = node_index;
        prev[closer] = node_index;
        for (index, removed) in [(opener, false), (closer, true)] {
            let Some(Piece::Delimiter(delimiter)) = &mut slots[index] else {
                unreachable!("matched pieces are delimiters");
            };
            delimiter.count -= length;
            if delimiter.count == 0 {
                if removed {
                    closer = delimiter_next[index];
                }
                slots[index] = None;
                unlink(&mut next, &mut prev, Some(&mut head), index);
                unlink(&mut delimiter_next, &mut delimiter_prev, None, index);
            }
        }
    }
    let mut ordered = Vec::new();
    let mut cursor = head;
    while cursor != NIL {
        if let Some(piece) = slots[cursor].take() {
            ordered.push(piece);
        }
        cursor = next[cursor];
    }
    pieces_to_inlines(ordered, ctx.ext.autolink_bare_uris)
}

/// Remove `index` from a linked list; `head` is updated when it was the first entry.
fn unlink(next: &mut [usize], prev: &mut [usize], head: Option<&mut usize>, index: usize) {
    let (before, after) = (prev[index], next[index]);
    if before == NIL {
        if let Some(head) = head {
            *head = after;
        }
    } else {
        next[before] = after;
    }
    if after != NIL {
        prev[after] = before;
    }
}

/// Convert resolved pieces to inlines, also returning the deepest wrapper nesting.
/// `emails` enables GFM email autolinks, which cmark-gfm finds in the final text.
fn pieces_to_inlines(pieces: Vec<Piece>, emails: bool) -> (Vec<Inline>, usize) {
    let flush = |out: &mut Vec<Inline>, text: &str| {
        if emails {
            push_text_with_emails(out, text);
        } else {
            push_text_inlines(out, &text.replace(SEGMENT, ""));
        }
    };
    let mut out = Vec::new();
    let mut text = String::new();
    let mut depth = 0;
    for piece in pieces {
        match piece {
            Piece::Text(value) => text.push_str(&value),
            Piece::Bracket(value) => text.push_str(value),
            Piece::Delimiter(delimiter) => {
                text.push_str(&literal_delimiter(delimiter.ch, delimiter.count));
            }
            Piece::Node(inline) => {
                flush(&mut out, &std::mem::take(&mut text));
                push_inline(&mut out, inline);
            }
            Piece::Nested(inline, nested) => {
                depth = depth.max(nested);
                flush(&mut out, &std::mem::take(&mut text));
                push_inline(&mut out, inline);
            }
            Piece::Attributes(attr) => {
                let chunk = split_last_chunk(&mut text);
                flush(&mut out, &std::mem::take(&mut text));
                let target = if chunk.is_empty() {
                    out.pop()
                } else {
                    let mut inlines = Vec::new();
                    flush(&mut inlines, &chunk);
                    (inlines.len() == 1).then(|| inlines.remove(0))
                };
                if let Some(target) = target {
                    out.push(apply_attributes(target, attr));
                }
            }
        }
    }
    flush(&mut out, &text);
    (out, depth)
}

/// Split off the text chunk an attribute applies to: a trailing word, a trailing
/// whitespace run, or a single trailing symbol.
fn split_last_chunk(text: &mut String) -> String {
    let Some(last) = text.chars().next_back() else {
        return String::new();
    };
    let start = if last == SEGMENT {
        text[..text.len() - 1].rfind(SEGMENT).unwrap_or(0)
    } else if last.is_alphanumeric() || last.is_whitespace() {
        let word = last.is_alphanumeric();
        text.char_indices()
            .rev()
            .take_while(|(_, ch)| {
                if word {
                    ch.is_alphanumeric()
                } else {
                    ch.is_whitespace()
                }
            })
            .last()
            .map_or(text.len(), |(index, _)| index)
    } else {
        text.len() - last.len_utf8()
    };
    text.split_off(start)
}

/// Attach attributes to an inline: directly for code, links, images and spans,
/// otherwise through a `wrapper` span.
fn apply_attributes(inline: Inline, attr: Attr) -> Inline {
    match inline {
        Inline::Code(mut existing, text) => {
            prepend_attributes(&mut existing, attr);
            Inline::Code(existing, text)
        }
        Inline::Link(mut existing, content, target) => {
            prepend_attributes(&mut existing, attr);
            Inline::Link(existing, content, target)
        }
        Inline::Image(mut existing, content, target) => {
            prepend_attributes(&mut existing, attr);
            Inline::Image(existing, content, target)
        }
        Inline::Span(mut existing, content) => {
            prepend_attributes(&mut existing, attr);
            Inline::Span(existing, content)
        }
        other => {
            let mut attr = attr;
            attr.key_values.insert(0, ("wrapper".into(), "1".into()));
            Inline::Span(attr, vec![other])
        }
    }
}

/// Push text, turning `local@domain.tld` into `mailto:` links. As in cmark-gfm the
/// local part is scanned back from `@`; the domain needs a dot and must not end in
/// `-` or `_`; trailing dots stay text.
fn push_text_with_emails(out: &mut Vec<Inline>, text: &str) {
    let mut emitted = 0;
    let mut search = 0;
    while let Some(offset) = text[search..].find('@') {
        let at = search + offset;
        search = at + 1;
        let local_start = text[emitted..at]
            .char_indices()
            .rev()
            .take_while(|(_, ch)| ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
            .last()
            .map(|(index, _)| emitted + index);
        let Some(local_start) = local_start else {
            continue;
        };
        let rest = &text[at + 1..];
        let run = rest
            .char_indices()
            .find(|(_, ch)| !(ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_')))
            .map_or(rest.len(), |(index, _)| index);
        let domain = rest[..run].trim_end_matches('.');
        if !domain.contains('.') || domain.ends_with(['-', '_']) {
            continue;
        }
        let end = at + 1 + domain.len();
        let label = &text[local_start..end];
        push_text_inlines(out, &text[emitted..local_start].replace(SEGMENT, ""));
        push_inline(
            out,
            Inline::Link(
                Attr::empty(),
                vec![Inline::Str(label.to_owned())],
                Target {
                    url: format!("mailto:{label}"),
                    title: String::new(),
                },
            ),
        );
        emitted = end;
        search = end;
    }
    push_text_inlines(out, &text[emitted..].replace(SEGMENT, ""));
}

/// Wikilinks decode entities but keep backslashes and inline markup literal.
fn decode_wikilink_entities(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some((entity, consumed)) = decode_entity(rest) {
            decoded.push_str(&entity);
            rest = &rest[consumed..];
        } else {
            decoded.push('&');
            rest = &rest[1..];
        }
    }
    decoded.push_str(rest);
    decoded
}

/// Pandoc's `Builder.text`: whitespace runs become `Space`, or `SoftBreak` with a newline.
pub(super) fn push_text_inlines(out: &mut Vec<Inline>, text: &str) {
    let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r');
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let space = is_space(first);
        let end = rest
            .char_indices()
            .find(|(_, ch)| is_space(*ch) != space)
            .map_or(rest.len(), |(index, _)| index);
        let run = &rest[..end];
        let inline = if !space {
            Inline::Str(run.to_owned())
        } else if run.contains(['\n', '\r']) {
            Inline::SoftBreak
        } else {
            Inline::Space
        };
        push_inline(out, inline);
        rest = &rest[end..];
    }
}

/// Append with the merging Pandoc's CommonMark reader performs.
pub(super) fn push_inline(out: &mut Vec<Inline>, inline: Inline) {
    let Some(last) = out.last_mut() else {
        out.push(inline);
        return;
    };
    match (last, inline) {
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak, Inline::Space | Inline::SoftBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
        (last @ Inline::Space, inline @ (Inline::SoftBreak | Inline::LineBreak))
        | (last @ Inline::SoftBreak, inline @ Inline::LineBreak) => *last = inline,
        (Inline::Str(left), Inline::Str(right)) => left.push_str(&right),
        // Adjacent same-kind wrappers join, but their contents are not re-normalized.
        (Inline::Emph(left), Inline::Emph(right))
        | (Inline::Strong(left), Inline::Strong(right))
        | (Inline::Subscript(left), Inline::Subscript(right))
        | (Inline::Superscript(left), Inline::Superscript(right))
        | (Inline::Strikeout(left), Inline::Strikeout(right)) => left.extend(right),
        (_, inline) => out.push(inline),
    }
}
