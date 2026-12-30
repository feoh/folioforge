//! Markup under construction, and its layout into lines.

use crate::layout::{self, Doc, Node};
use crate::writer::WrapMode;
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Piece {
    /// The next bytes of [`Markup::text`], which stay on one line.
    Text(usize),
    /// A space that may become a line break.
    Space,
    /// A space that `--wrap=preserve` keeps as a line break.
    SoftBreak,
    Newline,
    /// The next bytes of [`Markup::text`]: lines that no indentation reaches
    /// and whose width does not matter.
    Flush(usize),
}

/// Serialized HTML that still knows where its lines may break.
#[derive(Clone, Debug, Default)]
pub(crate) struct Markup {
    /// The characters of all pieces. A large document has millions of words,
    /// too many for a string each.
    text: String,
    pieces: Vec<Piece>,
    /// Attributes that every element outside of others gets after its own. One
    /// that the element has already is left out: the reference repeats it,
    /// which is an error in HTML and not well-formed in XML.
    outer_attributes: Attributes,
    /// The number of elements that are open.
    depth: usize,
}

pub(crate) type Attributes = Vec<(String, String)>;

impl Markup {
    /// Start a part of this markup whose outer elements get more attributes.
    pub fn part_with_attributes(&self, mut attributes: Attributes) -> Self {
        if self.depth == 0 {
            attributes.extend_from_slice(&self.outer_attributes);
        }
        Self {
            outer_attributes: attributes,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn space(&mut self) {
        self.pieces.push(Piece::Space);
    }

    pub fn soft_break(&mut self) {
        self.pieces.push(Piece::SoftBreak);
    }

    pub fn newline(&mut self) {
        self.pieces.push(Piece::Newline);
    }

    pub fn append(&mut self, other: Markup) {
        let mut pieces = other.pieces.as_slice();
        // Adjacent text must stay one piece: a piece is what fits a line.
        if let (Some(Piece::Text(last)), [Piece::Text(first), rest @ ..]) =
            (self.pieces.last_mut(), pieces)
        {
            *last += first;
            pieces = rest;
        }
        self.pieces.extend_from_slice(pieces);
        self.text.push_str(&other.text);
    }

    /// Append markup whose spaces must not break.
    pub fn raw(&mut self, source: &str) {
        for (index, line) in source.split('\n').enumerate() {
            if index > 0 {
                self.newline();
            }
            if line.is_empty() {
                continue;
            }
            if let Some(Piece::Text(length)) = self.pieces.last_mut() {
                *length += line.len();
            } else {
                self.pieces.push(Piece::Text(line.len()));
            }
            self.text.push_str(line);
        }
    }

    /// Append preformatted markup, whose width does not decide whether the
    /// line before it breaks.
    pub fn verbatim(&mut self, source: &str) {
        self.pieces.push(Piece::Flush(source.len()));
        self.text.push_str(source);
    }

    /// Append escaped text. Single spaces may break; longer runs may not.
    pub fn text(&mut self, source: &str) {
        self.words(source, escape_text);
    }

    pub fn text_with_quotes_escaped(&mut self, source: &str) {
        self.words(source, |word| {
            escape_text(word)
                .replace('\'', "&#39;")
                .replace('"', "&quot;")
        });
    }

    fn words(&mut self, source: &str, escape: impl Fn(&str) -> String) {
        let mut rest = source;
        while !rest.is_empty() {
            let word = rest.find(' ').unwrap_or(rest.len());
            if word > 0 {
                self.raw(&escape(&rest[..word]));
                rest = &rest[word..];
                continue;
            }
            let run = rest.len() - rest.trim_start_matches(' ').len();
            if run == 1 {
                self.space();
            } else {
                self.raw(&rest[..run]);
            }
            rest = &rest[run..];
        }
    }

    pub fn open(&mut self, name: &str, attributes: &[(String, String)]) {
        self.tag(name, attributes, ">");
        self.depth += 1;
    }

    pub fn void(&mut self, name: &str, attributes: &[(String, String)]) {
        self.tag(name, attributes, " />");
    }

    pub fn close(&mut self, name: &str) {
        self.raw("</");
        self.raw(name);
        self.raw(">");
        self.depth = self.depth.saturating_sub(1);
    }

    fn tag(&mut self, name: &str, attributes: &[(String, String)], end: &str) {
        self.raw("<");
        self.raw(name);
        let additional = if self.depth == 0 {
            std::mem::take(&mut self.outer_attributes)
        } else {
            Attributes::new()
        };
        let mut written = HashSet::new();
        for (key, value) in attributes.iter().chain(&additional) {
            if !additional.is_empty() && !written.insert(key) {
                continue;
            }
            self.space();
            self.raw(&format!("{key}=\"{}\"", escape_attribute(value)));
        }
        self.raw(end);
        if !additional.is_empty() {
            self.outer_attributes = additional;
        }
    }

    /// The same markup as a layout document, to be placed in others.
    pub fn into_doc(self, wrap: WrapMode) -> Doc {
        let mut doc = Doc::default();
        let mut rest = self.text.as_str();
        doc.nodes_mut()
            .extend(self.pieces.into_iter().map(|piece| match piece {
                Piece::Text(length) => Node::Text(take(&mut rest, length).to_owned()),
                Piece::SoftBreak if wrap == WrapMode::Preserve => Node::Cr,
                Piece::Space | Piece::SoftBreak => Node::Space,
                Piece::Newline => Node::NewLine,
                Piece::Flush(length) => Node::Flush(layout::text(take(&mut rest, length))),
            }));
        doc
    }

    /// Lay the markup out in lines of at most `columns` cells where possible.
    /// The result has no trailing newline.
    pub fn render(&self, wrap: WrapMode, columns: usize) -> String {
        let mut output = self.render_with_last_line_feeds(wrap, columns);
        output.truncate(output.trim_end_matches('\n').len());
        output
    }

    /// Like [`Self::render`], with the line feeds that end the text.
    pub fn render_with_last_line_feeds(&self, wrap: WrapMode, columns: usize) -> String {
        let mut output = String::new();
        let mut column = 0;
        // Text of no width also has a space after it.
        let mut line_has_text = false;
        let mut pieces = self.pieces.iter().peekable();
        let mut rest = self.text.as_str();
        while let Some(piece) = pieces.next() {
            match piece {
                Piece::Text(length) => {
                    let text = take(&mut rest, *length);
                    output.push_str(text);
                    column += cells(text);
                    line_has_text |= layout::holds_line(text);
                }
                Piece::Flush(length) => {
                    let source = take(&mut rest, *length);
                    output.push_str(source);
                    column = match source.rfind('\n') {
                        Some(end) => cells(&source[end + 1..]),
                        None => column + cells(source),
                    };
                }
                Piece::SoftBreak if wrap == WrapMode::Preserve => {
                    output.push('\n');
                    column = 0;
                    line_has_text = false;
                }
                Piece::Space | Piece::SoftBreak => {
                    if wrap != WrapMode::Auto {
                        output.push(' ');
                        column += 1;
                        continue;
                    }
                    if column == 0 && !line_has_text
                        || !matches!(pieces.peek(), Some(Piece::Text(_) | Piece::Flush(_)))
                    {
                        continue;
                    }
                    // Pieces up to the next break stay together.
                    let mut ahead = rest;
                    let word = pieces
                        .clone()
                        .map_while(|piece| match piece {
                            Piece::Text(length) => Some(cells(take(&mut ahead, *length))),
                            Piece::Flush(length) => {
                                take(&mut ahead, *length);
                                Some(0)
                            }
                            _ => None,
                        })
                        .sum::<usize>();
                    if column + 1 + word > columns {
                        output.push('\n');
                        column = 0;
                        line_has_text = false;
                    } else {
                        output.push(' ');
                        column += 1;
                    }
                }
                Piece::Newline => {
                    output.push('\n');
                    column = 0;
                    line_has_text = false;
                }
            }
        }
        output
    }
}

/// Columns that text occupies. Control characters take none.
fn cells(text: &str) -> usize {
    text.split(char::is_control)
        .map(UnicodeWidthStr::width)
        .sum()
}

/// Split off the first bytes.
fn take<'a>(rest: &mut &'a str, length: usize) -> &'a str {
    let (taken, after) = rest.split_at(length);
    *rest = after;
    taken
}

pub(crate) fn escape_text(source: &str) -> String {
    let mut escaped = String::with_capacity(source.len());
    let mut characters = source.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            // Ask for the arrow as text, not as an emoji.
            '↔' | '↩' if characters.peek() != Some(&'\u{fe0e}') => {
                escaped.push(character);
                escaped.push('\u{fe0e}');
            }
            _ => escaped.push(character),
        }
    }
    escaped
}

pub(crate) fn escape_attribute(source: &str) -> String {
    let mut escaped = String::with_capacity(source.len());
    for character in source.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::Markup;
    use crate::writer::WrapMode;

    #[test]
    fn single_spaces_break_and_longer_runs_do_not() {
        let mut markup = Markup::default();
        markup.open("p", &[]);
        markup.text("aaaa bbbb  cccc");
        markup.space();
        markup.space();
        markup.text("dd");
        markup.close("p");
        assert_eq!(
            markup.render(WrapMode::Auto, 9),
            "<p>aaaa\nbbbb  cccc\ndd</p>"
        );
        assert_eq!(
            markup.render(WrapMode::None, 9),
            "<p>aaaa bbbb  cccc  dd</p>"
        );
    }

    #[test]
    fn attributes_break_between_but_not_inside() {
        let mut markup = Markup::default();
        markup.open("a", &[("title".into(), "x y z".into())]);
        assert_eq!(markup.render(WrapMode::Auto, 5), "<a\ntitle=\"x y z\">");
    }
}
