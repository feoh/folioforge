//! Inlines written as CSL JSON rich text, the inverse of [`super::markup`].

use folio_core::model::{Inline, MathType};

pub(super) fn render(inlines: &[Inline]) -> String {
    let mut writer = RichText::default();
    writer.inlines(inlines);
    writer.output
}

/// Emphasis inside emphasis of the same kind switches it off again, and
/// quotation marks alternate.
#[derive(Default)]
struct RichText {
    output: String,
    italic: bool,
    bold: bool,
    small_caps: bool,
    in_double_quotes: bool,
}

impl RichText {
    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            self.inline(inline);
        }
    }

    fn inline(&mut self, inline: &Inline) {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) => self.output.push_str(text),
            Inline::Space | Inline::SoftBreak => self.output.push(' '),
            Inline::LineBreak => self.output.push('\n'),
            Inline::Emph(children) => {
                let outer = self.italic;
                self.italic = !outer;
                self.toggled(outer, "i", "font-style:normal;", children);
                self.italic = outer;
            }
            Inline::Strong(children) => {
                let outer = self.bold;
                self.bold = !outer;
                self.toggled(outer, "b", "font-weight:normal;", children);
                self.bold = outer;
            }
            Inline::SmallCaps(children) => {
                let outer = self.small_caps;
                self.small_caps = !outer;
                let style = if outer {
                    "font-variant:normal;"
                } else {
                    "font-variant:small-caps;"
                };
                self.styled(style, children);
                self.small_caps = outer;
            }
            Inline::Underline(children) => self.wrapped("<u>", children, "</u>"),
            Inline::Superscript(children) => self.wrapped("<sup>", children, "</sup>"),
            Inline::Subscript(children) => self.wrapped("<sub>", children, "</sub>"),
            Inline::Quoted(_, children) => {
                let outer = self.in_double_quotes;
                self.in_double_quotes = !outer;
                let (open, close) = if outer {
                    ("‘", "’")
                } else {
                    ("“", "”")
                };
                self.wrapped(open, children, close);
                self.in_double_quotes = outer;
            }
            Inline::Math(MathType::InlineMath, source) => {
                self.output.push_str(&format!("${source}$"));
            }
            Inline::Math(MathType::DisplayMath, source) => {
                self.output.push_str(&format!("$${source}$$"));
            }
            Inline::Strikeout(children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => self.inlines(children),
            Inline::RawInline(..) | Inline::Note(_) => {}
        }
    }

    fn toggled(&mut self, active: bool, tag: &str, off_style: &str, children: &[Inline]) {
        if active {
            self.styled(off_style, children);
        } else {
            self.wrapped(&format!("<{tag}>"), children, &format!("</{tag}>"));
        }
    }

    fn styled(&mut self, style: &str, children: &[Inline]) {
        self.wrapped(&format!("<span style=\"{style}\">"), children, "</span>");
    }

    fn wrapped(&mut self, open: &str, children: &[Inline], close: &str) {
        self.output.push_str(open);
        self.inlines(children);
        self.output.push_str(close);
    }
}
