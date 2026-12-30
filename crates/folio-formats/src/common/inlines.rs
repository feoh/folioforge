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
use super::source_pos::{Places, is_word, token_length, unranged};
use crate::repetition;
use folio_core::model::{Attr, Block, Inline, MathType, QuoteType, Target};
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;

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
    /// Where the run starts in the text.
    start: usize,
    /// How many marks at the start of the run have closed something.
    closed: usize,
}

/// Text with its place, which `sourcepos` keeps apart from the text around it.
#[derive(Debug)]
struct Token {
    text: String,
    start: usize,
    end: usize,
    /// It came from an escape or entity; see [`InlineParser::separate_text`].
    separate: bool,
}

#[derive(Debug)]
enum Piece {
    Text(String),
    /// Stands for `Text` where source positions are kept.
    Token(Token),
    /// `[` or `![` kept separate so a matched link can remove it, and its place.
    Bracket(&'static str, usize),
    Delimiter(Delimiter),
    /// A leaf inline, or one whose children never nest further (code, notes, autolinks).
    Node(Inline),
    /// Emphasis, a link or an image built from pieces, with its wrapper nesting depth.
    Nested(Inline, usize),
    /// `{…}` from the `attributes` extension; applies to the preceding inline.
    Attributes(Attr),
}

type ReferenceTarget = (Target, Attr, usize, Option<(Attr, usize)>);

struct Bracket {
    piece: usize,
    image: bool,
    active: bool,
    text_start: usize,
}

struct InlineParser<'a, 'c> {
    ctx: &'c InlineContext<'c>,
    /// Source positions, for `sourcepos` only.
    places: Option<Places<'c>>,
    src: &'a str,
    pos: usize,
    pieces: Vec<Piece>,
    brackets: Vec<Bracket>,
    next_sequence: usize,
    /// Terminators (`-->`, `?>`, `]]>`) known to be absent from the rest of the text.
    missing_html_terminators: [bool; 3],
    next_wikilink_bracket: usize,
}

pub(super) fn parse_inlines(
    text: &str,
    ctx: &InlineContext<'_>,
    mut places: Option<Places<'_>>,
) -> Vec<Inline> {
    let start = skip_whitespace(text);
    if let Some(places) = &mut places {
        places.base += start;
    }
    let text = text[start..].trim_end_matches([' ', '\t', '\n']);
    let mut parser = InlineParser {
        ctx,
        places,
        src: text,
        pos: 0,
        pieces: Vec::new(),
        brackets: Vec::new(),
        next_sequence: 0,
        missing_html_terminators: [false; 3],
        next_wikilink_bracket: 0,
    };
    parser.run();
    resolve_pieces(parser.pieces, ctx, parser.places.as_ref()).0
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

    /// Add text that stands for the next `length` bytes of the source.
    fn text(&mut self, text: &str, length: usize) {
        let start = self.pos;
        self.pos += length;
        if self.places.is_some() {
            self.pieces.push(Piece::Token(Token {
                text: text.to_owned(),
                start,
                end: self.pos,
                separate: false,
            }));
        } else if let Some(Piece::Text(last)) = self.pieces.last_mut() {
            last.push_str(text);
        } else {
            self.pieces.push(Piece::Text(text.to_owned()));
        }
    }

    /// Text from an escape or entity. Pandoc's parser yields it as its own text node,
    /// which bounds email autolinks and inline attribute targets; the boundary is
    /// marked with NUL, which cannot occur in block text (NUL becomes U+FFFD).
    fn separate_text(&mut self, text: &str, length: usize) {
        if self.places.is_none() {
            self.text(&format!("{SEGMENT}{text}{SEGMENT}"), length);
            return;
        }
        self.text(text, length);
        if let Some(Piece::Token(token)) = self.pieces.last_mut() {
            token.separate = true;
        }
    }

    /// Add an inline that stands for the next `length` bytes of the source.
    fn node(&mut self, inline: Inline, length: usize) {
        let start = self.pos;
        self.pos += length;
        let inline = ranged(self.places.as_ref(), inline, start, self.pos);
        self.pieces.push(Piece::Node(inline));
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
                        self.text("{", 1);
                    }
                }
                // The bracket after it belongs to a note.
                '!' if self.note_at(self.pos + 1).is_some() => self.text("!", 1),
                '!' if self.rest().starts_with("![") => {
                    self.pieces.push(Piece::Bracket("![", self.pos));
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
                        self.separate_text(&decoded, consumed);
                    } else {
                        self.text("&", 1);
                    }
                }
                '$' if self.ctx.ext.tex_math_dollars => self.math(),
                ':' if self.ctx.ext.emoji => {
                    if !self.emoji() {
                        self.text(":", 1);
                    }
                }
                '-' if self.ctx.ext.smart => self.dashes(),
                '.' if self.ctx.ext.smart && self.rest().starts_with("...") => {
                    self.text("\u{2026}", 3);
                }
                _ => {
                    if self.ctx.ext.autolink_bare_uris
                        && ch.is_alphanumeric()
                        && let Some((label, url, consumed)) =
                            bare_autolink(self.rest(), self.char_before(self.pos))
                    {
                        self.node(
                            Inline::Link(
                                Attr::empty(),
                                vec![Inline::Str(label)],
                                Target {
                                    url,
                                    title: String::new(),
                                },
                            ),
                            consumed,
                        );
                        continue;
                    }
                    let length = if self.places.is_some() {
                        token_length(self.rest())
                    } else {
                        ch.len_utf8()
                    };
                    let src = self.src;
                    self.text(&src[self.pos..self.pos + length], length);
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
        match self.pieces.last_mut() {
            Some(Piece::Text(text)) => {
                let trimmed = text.trim_end_matches(' ').len();
                hard = text.len() - trimmed >= 2;
                text.truncate(trimmed);
            }
            Some(Piece::Token(token))
                if !token.separate && token.text.trim_end_matches([' ', '\t']).is_empty() =>
            {
                hard = token.text.len() >= 2;
                self.pieces.pop();
            }
            _ => {}
        }
        let inline = if hard || self.ctx.ext.hard_line_breaks {
            Inline::LineBreak
        } else {
            Inline::SoftBreak
        };
        // Only the blanks that make a line break hard have a range.
        let inline = match &self.places {
            Some(places) if hard => {
                let blanks = self.src[..self.pos].trim_end_matches(' ').len();
                places.ranged(inline, blanks, self.pos)
            }
            Some(_) => unranged(inline),
            None => inline,
        };
        self.pieces.push(Piece::Node(inline));
        self.pos += 1;
        self.skip_line_start_spaces();
    }

    fn backslash(&mut self) {
        match self.src[self.pos + 1..].chars().next() {
            Some('\n') => {
                self.node(Inline::LineBreak, 1);
                self.pos += 1;
                self.skip_line_start_spaces();
            }
            Some(next) if is_ascii_punctuation(next) => {
                let mut buffer = [0; 4];
                self.separate_text(next.encode_utf8(&mut buffer), 2);
            }
            _ => self.text("\\", 1),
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
                let end = candidate + run;
                let length = end - self.pos;
                if self.ctx.ext.raw_attribute
                    && let Some((format, consumed)) = parse_raw_attribute(&self.src[end..])
                {
                    self.node(Inline::RawInline(format, content), length + consumed);
                } else {
                    self.node(Inline::Code(Attr::empty(), content), length);
                }
                return;
            }
            search = candidate + length;
        }
        let ticks = "`".repeat(run);
        self.text(&ticks, run);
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
        if !can_open && !can_close {
            self.text(&literal_delimiter(ch, count), count);
            return;
        }
        self.pieces.push(Piece::Delimiter(Delimiter {
            ch,
            count,
            original: count,
            can_open,
            can_close,
            sequence: self.next_sequence,
            start: self.pos,
            closed: 0,
        }));
        self.pos += count;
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
        let link = Inline::Link(
            Attr {
                classes: vec!["wikilink".into()],
                ..Attr::empty()
            },
            inlines,
            Target {
                url: target.trim().to_owned(),
                title: String::new(),
            },
        );
        if bang {
            self.text("!", 1);
        }
        self.node(link, end + 2 - self.pos);
        true
    }

    /// The blocks of the note that `at` refers to, and the length of the reference.
    fn note_at(&self, at: usize) -> Option<(&Vec<Block>, usize)> {
        let (label, length) = footnote_label(&self.src[at..]).filter(|_| self.ctx.ext.footnotes)?;
        let blocks = self.ctx.footnotes.get(&normalize_label(label))?;
        Some((blocks, length))
    }

    fn open_bracket(&mut self) {
        if let Some((blocks, length)) = self.note_at(self.pos)
            && let Some(blocks) = repetition::copy(blocks)
        {
            self.node(Inline::Note(blocks), length);
            return;
        }
        self.pieces.push(Piece::Bracket("[", self.pos));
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
            self.text("]", 1);
            return;
        };
        if !bracket.active {
            self.brackets.pop();
            self.text("]", 1);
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
                let end = std::mem::replace(&mut self.pos, bracket.text_start - 2);
                self.text("!", 1);
                self.pos = end;
            }
            let (inlines, depth) = resolve_pieces(content, self.ctx, self.places.as_ref());
            let end = after + consumed;
            let span = Inline::Span(attr, inlines);
            let span = ranged(self.places.as_ref(), span, bracket.text_start - 1, end);
            self.pieces.push(self.nested(span, depth));
            self.pos = end;
            return;
        }
        let Some((mut target, attr, end, added)) = inline_target
            .map(|(target, end)| (target, Attr::empty(), end, None))
            .or_else(|| self.reference_target(bracket.text_start))
        else {
            self.brackets.pop();
            self.text("]", 1);
            return;
        };
        let bracket = self.brackets.pop().expect("bracket checked above");
        let content = self.pieces.split_off(bracket.piece + 1);
        self.pieces.pop();
        let (inlines, depth) = resolve_pieces(content, self.ctx, self.places.as_ref());
        if let Some(directory) = self.ctx.link_base {
            super::scan::rebase_target(directory, &mut target.url);
        }
        let added_length = added.as_ref().map_or(0, |(_, length)| *length);
        let start = bracket.text_start - if bracket.image { 2 } else { 1 };
        let inline = if bracket.image {
            Inline::Image(attr, inlines, target)
        } else {
            Inline::Link(attr, inlines, target)
        };
        let mut inline = ranged(self.places.as_ref(), inline, start, end);
        if let Some((mut added, _)) = added
            && let Inline::Image(attr, ..) | Inline::Link(attr, ..) = &mut inline
        {
            append_attributes(&mut added, std::mem::replace(attr, Attr::empty()));
            *attr = added;
        }
        self.pieces.push(self.nested(inline, depth));
        if !bracket.image {
            for earlier in &mut self.brackets {
                if !earlier.image {
                    earlier.active = false;
                }
            }
        }
        self.pos = end + added_length;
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

    /// Resolve a full, collapsed or shortcut reference after `]`: the target, the
    /// definition's attributes, the end, and the attributes after it with their length.
    fn reference_target(&self, text_start: usize) -> Option<ReferenceTarget> {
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
        let added = self
            .ctx
            .ext
            .attributes
            .then(|| parse_attributes(&self.src[end..]))
            .flatten();
        Some((
            Target {
                url: repetition::copy(&definition.url)?,
                title: repetition::copy(&definition.title)?,
            },
            repetition::copy(&definition.attr)?,
            end,
            added,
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
            self.node(
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str(label)],
                    Target {
                        url,
                        title: String::new(),
                    },
                ),
                consumed,
            );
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
            let raw = without_indentation(&self.rest()[..length]);
            self.node(Inline::RawInline("html".into(), raw), length);
            return;
        }
        self.text("<", 1);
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
        let mut attr = Attr {
            identifier: String::new(),
            classes: vec!["emoji".into()],
            key_values: vec![("data-emoji".into(), alias.to_owned())],
        };
        // The attributes after it belong to the span, and to its range.
        let end = self.pos + 1 + length + 1;
        let mut consumed = end - self.pos;
        if self.ctx.ext.attributes
            && let Some((added, length)) = parse_attributes(&self.src[end..])
        {
            prepend_attributes(&mut attr, added);
            consumed += length;
        }
        let emoji = vec![Inline::Str(EMOJI[index].1.to_owned())];
        self.node(Inline::Span(attr, emoji), consumed);
        true
    }

    fn math(&mut self) {
        let rest = self.rest();
        if let Some(body) = rest.strip_prefix("$$")
            && let Some(end) = display_math_end(body)
        {
            let content = without_indentation(&body[..end]);
            self.node(Inline::Math(MathType::DisplayMath, content), 2 + end + 2);
            return;
        }
        if let Some(end) = inline_math_end(&rest[1..]) {
            let mut content = without_indentation(&rest[1..1 + end]);
            if self.ctx.ext.tex_math_gfm {
                content = strip_gfm_math_ticks(&content);
            }
            self.node(Inline::Math(MathType::InlineMath, content), 1 + end + 1);
            return;
        }
        self.text("$", 1);
    }

    fn dashes(&mut self) {
        let count = self.rest().bytes().take_while(|byte| *byte == b'-').count();
        if count == 1 {
            self.text("-", 1);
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
        self.text(&text, count);
    }
}

/// The inline with its source range, where positions are kept.
fn ranged(places: Option<&Places<'_>>, inline: Inline, start: usize, end: usize) -> Inline {
    match places {
        Some(places) => places.ranged(inline, start, end),
        None => inline,
    }
}

fn skip_whitespace(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t', '\n']).len()
}

/// A paragraph's text has no blanks at the start of a line.
fn without_indentation(text: &str) -> String {
    let mut lines = text.split('\n');
    let mut out = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        out.push('\n');
        out.push_str(line.trim_start_matches([' ', '\t']));
    }
    out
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
    // Other spaces, such as a no-break space, are text.
    let is_blank = |character: char| matches!(character, ' ' | '\t' | '\n' | '\r');
    if body.chars().next().is_none_or(is_blank) {
        return None;
    }
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 1 + body[index + 1..].chars().next().map_or(0, char::len_utf8),
            // A comment hides what follows it in the line.
            b'%' => index += body[index..].find('\n')? + 1,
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
                if index == 0 || before.is_some_and(is_blank) {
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
            // A comment hides what follows it in the line.
            b'%' => index += body[index..].find('\n')? + 1,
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

/// Punctuation that a bare URL does not end with.
const AUTOLINK_TRAILING: [char; 10] = ['?', '!', '.', ',', ':', '*', '_', '~', '\'', '"'];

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
    // A `<` after punctuation that could end the sentence does not end it.
    let mut brackets = 0usize;
    let mut before = text[..end].chars().next_back();
    end += text[end..]
        .find(|ch: char| match (ch, before.replace(ch)) {
            ('[', _) => {
                brackets += 1;
                false
            }
            (']', _) if brackets > 0 => {
                brackets -= 1;
                false
            }
            (']', _) => true,
            ('<', Some(before)) => before != ';' && !AUTOLINK_TRAILING.contains(&before),
            _ => ch.is_whitespace(),
        })
        .unwrap_or(text.len() - end);
    let mut label = &text[..end];
    loop {
        if let Some(stripped) = label
            .strip_suffix(AUTOLINK_TRAILING)
            .or_else(|| label.strip_suffix('<'))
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
        } else if let Some(stripped) = label.strip_suffix(';') {
            label = stripped;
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
fn resolve_pieces(
    pieces: Vec<Piece>,
    ctx: &InlineContext<'_>,
    places: Option<&Places<'_>>,
) -> (Vec<Inline>, usize) {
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
        // Pandoc looks at the marks that are left here, not at the whole run.
        let key = (ch, closer_can_open, closer_count % 3);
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
                let text = literal_delimiter(ch, closer_count);
                slots[closer] = Some(match (&slots[closer], places) {
                    (Some(Piece::Delimiter(delimiter)), Some(_)) => Piece::Token(Token {
                        text,
                        start: delimiter.start,
                        end: delimiter.start + closer_count,
                        separate: false,
                    }),
                    _ => Piece::Text(text),
                });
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
        let (inlines, depth) = pieces_to_inlines(inner, ctx.ext.autolink_bare_uris, places);
        let node = if depth >= MAX_INLINE_DEPTH {
            ctx.depth_exceeded.set(true);
            Piece::Node(Inline::Str(String::new()))
        } else {
            let start = match &slots[opener] {
                Some(Piece::Delimiter(opener)) => {
                    opener.start + opener.closed + opener.count - length
                }
                _ => unreachable!("matched pieces are delimiters"),
            };
            // As in Pandoc, what closes counts from the start of the run each
            // time, also when some of its marks have closed something before.
            let end = match &mut slots[closer] {
                Some(Piece::Delimiter(closer)) => {
                    closer.closed += length;
                    closer.start + length
                }
                _ => unreachable!("matched pieces are delimiters"),
            };
            let inline = ranged(places, wrap(ch, length, inlines), start, end);
            Piece::Nested(inline, depth + 1)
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
    pieces_to_inlines(ordered, ctx.ext.autolink_bare_uris, places)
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
fn pieces_to_inlines(
    pieces: Vec<Piece>,
    emails: bool,
    places: Option<&Places<'_>>,
) -> (Vec<Inline>, usize) {
    if let Some(places) = places {
        return pieces_to_ranged_inlines(pieces, emails, places);
    }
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
            Piece::Text(value) | Piece::Token(Token { text: value, .. }) => text.push_str(&value),
            Piece::Bracket(value, _) => text.push_str(value),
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

/// As [`pieces_to_inlines`], with a source range for every inline. The tokens
/// stay apart, so an attribute applies to the inline before it as it is.
fn pieces_to_ranged_inlines(
    pieces: Vec<Piece>,
    emails: bool,
    places: &Places<'_>,
) -> (Vec<Inline>, usize) {
    let mut out = Vec::new();
    let mut tokens: Vec<Token> = Vec::new();
    let mut depth = 0;
    for piece in pieces {
        let mut token = |text: String, start: usize| {
            tokens.push(Token {
                end: start + text.len(),
                text,
                start,
                separate: false,
            });
        };
        let inline = match piece {
            Piece::Token(token) => {
                tokens.push(token);
                continue;
            }
            // Without places only; the text has none.
            Piece::Text(_) => continue,
            Piece::Bracket(value, start) => {
                for (offset, mark) in value.char_indices() {
                    token(mark.to_string(), start + offset);
                }
                continue;
            }
            Piece::Delimiter(delimiter) => {
                tokens.push(Token {
                    text: literal_delimiter(delimiter.ch, delimiter.count),
                    start: delimiter.start,
                    end: delimiter.start + delimiter.count,
                    separate: false,
                });
                continue;
            }
            Piece::Node(inline) => Some(inline),
            Piece::Nested(inline, nested) => {
                depth = depth.max(nested);
                Some(inline)
            }
            Piece::Attributes(attr) => {
                push_tokens(&mut out, std::mem::take(&mut tokens), emails, places);
                out.pop()
                    .map(|target| apply_attributes(without_leaf_range(target), attr))
            }
        };
        push_tokens(&mut out, std::mem::take(&mut tokens), emails, places);
        out.extend(inline);
    }
    push_tokens(&mut out, tokens, emails, places);
    (out, depth)
}

/// Pandoc drops the range of a formula or note that has attributes.
fn without_leaf_range(inline: Inline) -> Inline {
    match inline {
        Inline::Span(_, mut content)
            if matches!(content.as_slice(), [Inline::Math(..) | Inline::Note(_)]) =>
        {
            content.remove(0)
        }
        inline => inline,
    }
}

/// Add tokens that stand next to each other, with the email links in them.
fn push_tokens(out: &mut Vec<Inline>, tokens: Vec<Token>, emails: bool, places: &Places<'_>) {
    let push = |out: &mut Vec<Inline>, text: &str, start: usize, end: usize| {
        let mut inlines = Vec::new();
        push_text_inlines(&mut inlines, text);
        out.push(places.ranged_text(inlines, start, end));
    };
    if !emails || tokens.iter().all(|token| token.text != "@") {
        for token in tokens {
            push(out, &token.text, token.start, token.end);
        }
        return;
    }
    let mut text = String::new();
    let mut offsets = Vec::new();
    for token in &tokens {
        if token.separate {
            text.push(SEGMENT);
        }
        offsets.push(text.len());
        text.push_str(&token.text);
        if token.separate {
            text.push(SEGMENT);
        }
    }
    let mut email = next_email(&text, 0);
    for (token, offset) in tokens.iter().zip(offsets) {
        let mut done = 0;
        while let Some((start, end)) = email.clone().map(|range| (range.start, range.end)) {
            let token_end = offset + token.text.len();
            if start >= token_end {
                break;
            }
            if start >= offset {
                let before = start - offset;
                if before > done {
                    let from = token.start + done;
                    push(out, &token.text[done..before], from, token.start + before);
                }
                // The address holds no replaced text, so its length is that in the source.
                let from = token.start + before;
                let link = email_link(&text[start..end]);
                out.push(places.ranged(link, from, from + end - start));
            }
            done = token.text.len().min(end - offset);
            if end > token_end {
                break;
            }
            email = next_email(&text, end);
        }
        if done < token.text.len() {
            push(out, &token.text[done..], token.start + done, token.end);
        }
    }
}

/// Split off the text chunk an attribute applies to: a trailing word, a trailing
/// run of spaces, or a single trailing symbol.
fn split_last_chunk(text: &mut String) -> String {
    let Some(last) = text.chars().next_back() else {
        return String::new();
    };
    let start = if last == SEGMENT {
        text[..text.len() - 1].rfind(SEGMENT).unwrap_or(0)
    } else if last == ' ' {
        text.trim_end_matches(' ').len()
    } else if is_word(last) {
        text.trim_end_matches(is_word).len()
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

/// Push text, turning `local@domain.tld` into `mailto:` links.
fn push_text_with_emails(out: &mut Vec<Inline>, text: &str) {
    let mut emitted = 0;
    while let Some(email) = next_email(text, emitted) {
        push_text_inlines(out, &text[emitted..email.start].replace(SEGMENT, ""));
        push_inline(out, email_link(&text[email.clone()]));
        emitted = email.end;
    }
    push_text_inlines(out, &text[emitted..].replace(SEGMENT, ""));
}

fn email_link(address: &str) -> Inline {
    Inline::Link(
        Attr::empty(),
        vec![Inline::Str(address.to_owned())],
        Target {
            url: format!("mailto:{address}"),
            title: String::new(),
        },
    )
}

/// The first email address at `from` or later. As in cmark-gfm the local part is
/// scanned back from `@`; the domain needs a dot and must not end in `-` or `_`;
/// trailing dots stay text.
fn next_email(text: &str, from: usize) -> Option<Range<usize>> {
    let mut search = from;
    while let Some(offset) = text[search..].find('@') {
        let at = search + offset;
        search = at + 1;
        let local_start = text[from..at]
            .char_indices()
            .rev()
            .take_while(|(_, ch)| ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_' | '+'))
            .last()
            .map(|(index, _)| from + index);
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
        return Some(local_start..at + 1 + domain.len());
    }
    None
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
