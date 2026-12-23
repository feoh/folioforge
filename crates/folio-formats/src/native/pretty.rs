//! Layout of Haskell values: each constructor, list, tuple or record goes on
//! one line if it fits and otherwise puts each part on a line of its own.

/// A document with the width it needs on a single line.
pub(super) struct Doc {
    width: usize,
    content: Content,
}

enum Content {
    Text(String),
    /// Parts set side by side.
    Beside(Vec<Doc>),
    /// Parts separated by spaces, or stacked and aligned. All parts but the
    /// first are indented by this much when stacked.
    Separated(usize, Vec<Doc>),
}

impl Doc {
    pub(super) fn text(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            // Literals are ASCII.
            width: text.len(),
            content: Content::Text(text),
        }
    }

    fn beside(parts: Vec<Doc>) -> Self {
        Self {
            width: parts.iter().map(|part| part.width).sum(),
            content: Content::Beside(parts),
        }
    }

    fn separated(indent: usize, parts: Vec<Doc>) -> Self {
        let spaces = parts.len().saturating_sub(1);
        Self {
            width: parts.iter().map(|part| part.width).sum::<usize>() + spaces,
            content: Content::Separated(indent, parts),
        }
    }

    pub(super) fn constructor(name: &str, arguments: Vec<Doc>) -> Self {
        Self::separated(2, vec![Self::text(name), Self::separated(0, arguments)])
    }

    pub(super) fn parenthesized(self) -> Self {
        Self::beside(vec![Self::text("("), self, Self::text(")")])
    }

    pub(super) fn list(items: Vec<Doc>) -> Self {
        Self::block("[", "]", items)
    }

    pub(super) fn tuple(items: Vec<Doc>) -> Self {
        Self::block("(", ")", items)
    }

    pub(super) fn record(name: &str, fields: Vec<(&str, Doc)>) -> Self {
        let fields = fields
            .into_iter()
            .map(|(name, value)| Self::separated(2, vec![Self::text(format!("{name} =")), value]))
            .collect();
        Self::separated(2, vec![Self::text(name), Self::block("{", "}", fields)])
    }

    fn block(open: &str, close: &str, items: Vec<Doc>) -> Self {
        if items.is_empty() {
            return Self::text(format!("{open}{close}"));
        }
        let mut parts: Vec<Doc> = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let lead = if index == 0 { open } else { "," };
                Self::beside(vec![Self::text(format!("{lead} ")), item])
            })
            .collect();
        parts.push(Self::text(close));
        Self::separated(0, parts)
    }

    pub(super) fn render(&self, columns: usize, reserved: usize) -> String {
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
    fn write(&mut self, doc: &Doc, trailing: usize) {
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
            Content::Separated(indent, parts) => {
                let end = self.column + doc.width + trailing;
                if end <= self.columns && end - self.indent <= self.ribbon {
                    self.write_line(doc);
                    return;
                }
                let start = self.column;
                for (index, part) in parts.iter().enumerate() {
                    if index > 0 {
                        self.output.push('\n');
                        self.indent = start + indent;
                        self.column = self.indent;
                        self.output.extend(std::iter::repeat_n(' ', self.indent));
                    }
                    let is_last = index + 1 == parts.len();
                    self.write(part, if is_last { trailing } else { 0 });
                }
            }
        }
    }

    fn write_line(&mut self, doc: &Doc) {
        match &doc.content {
            Content::Text(text) => {
                self.output.push_str(text);
                self.column += text.len();
            }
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
