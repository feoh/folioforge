//! Layout of Haskell values: each constructor, list, tuple or record goes on
//! one line if it fits and otherwise puts each part on a line of its own.

use std::borrow::Cow;

/// A document with the width it needs on a single line.
pub(super) struct Doc<'a> {
    width: usize,
    content: Content<'a>,
}

/// A list with more items than this is laid out item by item, so that the parts
/// of a large document are not all in memory at once.
const LONG_LIST: usize = 256;
/// What each item of a list needs at least: a bracket or comma, a space and one
/// more character.
const ITEM_WIDTH: usize = 3;

enum Content<'a> {
    Text(Cow<'static, str>),
    /// So many items of a list, made when they are written. The width of the
    /// document is only the least that they can need.
    LongList(usize, Box<dyn Fn(usize) -> Doc<'a> + 'a>),
    /// Parts set side by side.
    Beside(Vec<Doc<'a>>),
    /// Parts separated by spaces, or stacked and aligned. All parts but the
    /// first are indented by this much when stacked.
    Separated(usize, Vec<Doc<'a>>),
}

impl<'a> Doc<'a> {
    pub(super) fn text(text: impl Into<Cow<'static, str>>) -> Self {
        let text = text.into();
        Self {
            // Literals are ASCII.
            width: text.len(),
            content: Content::Text(text),
        }
    }

    fn beside(parts: Vec<Doc<'a>>) -> Self {
        Self {
            width: parts.iter().map(|part| part.width).sum(),
            content: Content::Beside(parts),
        }
    }

    fn separated(indent: usize, parts: Vec<Doc<'a>>) -> Self {
        let spaces = parts.len().saturating_sub(1);
        Self {
            width: parts.iter().map(|part| part.width).sum::<usize>() + spaces,
            content: Content::Separated(indent, parts),
        }
    }

    pub(super) fn constructor(name: &'static str, arguments: Vec<Doc<'a>>) -> Self {
        Self::separated(2, vec![Self::text(name), Self::separated(0, arguments)])
    }

    pub(super) fn parenthesized(self) -> Self {
        Self::beside(vec![Self::text("("), self, Self::text(")")])
    }

    pub(super) fn list(items: Vec<Doc<'a>>) -> Self {
        Self::block("[", "]", items)
    }

    pub(super) fn list_of<T>(items: &'a [T], each: fn(&'a T) -> Self) -> Self {
        if items.len() <= LONG_LIST {
            return Self::list(items.iter().map(each).collect());
        }
        Self {
            width: items.len() * ITEM_WIDTH,
            content: Content::LongList(items.len(), Box::new(move |index| each(&items[index]))),
        }
    }

    pub(super) fn tuple(items: Vec<Doc<'a>>) -> Self {
        Self::block("(", ")", items)
    }

    pub(super) fn record(name: &'static str, fields: Vec<(&str, Doc<'a>)>) -> Self {
        let fields = fields
            .into_iter()
            .map(|(name, value)| Self::separated(2, vec![Self::text(format!("{name} =")), value]))
            .collect();
        Self::separated(2, vec![Self::text(name), Self::block("{", "}", fields)])
    }

    fn block(open: &'static str, close: &'static str, items: Vec<Doc<'a>>) -> Self {
        if items.is_empty() {
            return Self::text(format!("{open}{close}"));
        }
        let mut parts: Vec<Doc<'a>> = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let lead = if index == 0 { open } else { "," };
                Self::beside(vec![Self::text(lead), Self::text(" "), item])
            })
            .collect();
        parts.push(Self::text(close));
        Self::separated(0, parts)
    }

    /// The same document with all of its items and its exact width.
    fn complete(self) -> Self {
        let complete = |parts: Vec<Self>| parts.into_iter().map(Self::complete).collect();
        match self.content {
            Content::Text(text) => Self::text(text),
            Content::LongList(count, item) => {
                Self::list((0..count).map(|index| item(index).complete()).collect())
            }
            Content::Beside(parts) => Self::beside(complete(parts)),
            Content::Separated(indent, parts) => Self::separated(indent, complete(parts)),
        }
    }

    pub(super) fn render(self, columns: usize, reserved: usize) -> String {
        // A long list fits on no line of the usual lengths.
        if columns >= LONG_LIST * ITEM_WIDTH {
            self.complete().render_within(columns, reserved)
        } else {
            self.render_within(columns, reserved)
        }
    }

    fn render_within(&self, columns: usize, reserved: usize) -> String {
        let mut layout = Layout {
            output: String::new(),
            columns,
            // Text between the indentation and the end of a line.
            ribbon: (columns as f64 / 1.2).round() as usize,
            column: 0,
            indent: 0,
        };
        layout.write(self, reserved);
        layout.output
    }
}

struct Layout {
    output: String,
    columns: usize,
    ribbon: usize,
    column: usize,
    /// Indentation of the current line.
    indent: usize,
}

impl Layout {
    /// Write `doc` when `trailing` more columns must fit after its last line.
    fn write(&mut self, doc: &Doc<'_>, trailing: usize) {
        match &doc.content {
            Content::Text(text) => {
                self.output.push_str(text);
                self.column += text.len();
            }
            Content::Beside(parts) => {
                let mut rest: usize = parts.iter().map(|part| part.width).sum();
                for part in parts {
                    rest -= part.width;
                    self.write(part, trailing + rest);
                }
            }
            Content::LongList(count, item) => {
                let start = self.column;
                for index in 0..*count {
                    self.output.push_str(if index == 0 { "[ " } else { ", " });
                    self.column += 2;
                    self.write(&item(index), 0);
                    self.new_line(start);
                }
                self.output.push(']');
                self.column += 1;
            }
            Content::Separated(indent, parts) => {
                let end = self.column + doc.width + trailing;
                if end <= self.columns && end - self.indent <= self.ribbon {
                    self.write_line(doc);
                    return;
                }
                let start = self.column;
                for (index, part) in parts.iter().enumerate() {
                    if index > 0 {
                        self.new_line(start + indent);
                    }
                    let is_last = index + 1 == parts.len();
                    self.write(part, if is_last { trailing } else { 0 });
                }
            }
        }
    }

    fn new_line(&mut self, indent: usize) {
        self.output.push('\n');
        self.indent = indent;
        self.column = indent;
        self.output.extend(std::iter::repeat_n(' ', indent));
    }

    fn write_line(&mut self, doc: &Doc<'_>) {
        match &doc.content {
            Content::Text(text) => {
                self.output.push_str(text);
                self.column += text.len();
            }
            Content::LongList(..) => self.write(doc, 0),
            Content::Beside(parts) => parts.iter().for_each(|part| self.write_line(part)),
            Content::Separated(_, parts) => {
                for (index, part) in parts.iter().enumerate() {
                    if index > 0 {
                        self.output.push(' ');
                        self.column += 1;
                    }
                    self.write_line(part);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Doc, LONG_LIST};

    #[test]
    fn a_long_list_looks_like_one_made_at_once() {
        let numbers = (0..LONG_LIST + 1).collect::<Vec<_>>();
        let item = |number: &usize| {
            let inner = Doc::tuple(vec![Doc::text(number.to_string()), Doc::text("x")]);
            Doc::constructor("Item", vec![inner, Doc::list(Vec::new())])
        };
        let around = |list| Doc::constructor("Around", vec![Doc::text("y"), list]).parenthesized();
        for columns in [12, 20, 72, 5000, 50_000] {
            let whole = around(Doc::list(numbers.iter().map(item).collect()));
            let long = around(Doc::list_of(&numbers, item));
            assert_eq!(
                long.render(columns, 1),
                whole.render(columns, 1),
                "{columns}"
            );
        }
    }
}
