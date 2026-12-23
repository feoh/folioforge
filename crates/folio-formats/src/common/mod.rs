//! CommonMark-family input and output adapters.
mod attributes;
mod blocks;
mod east_asian;
pub(crate) mod emoji;
mod entities;
pub(crate) use entities::named_entity;
mod inlines;
mod reader;
mod scan;
mod yaml;

pub use reader::CommonMarkReader;
use reader::Extensions;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Attr, Block, Document, Inline, ListNumberDelimiter, MathType, Table};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    CommonMark,
    CommonMarkX,
    Gfm,
}

pub struct CommonMarkWriter(pub Profile);

impl Writer for CommonMarkWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut extensions = BTreeMap::from([
            ("raw_html", self.0 != Profile::CommonMarkX),
            ("alerts", self.0 != Profile::CommonMark),
            ("attributes", self.0 == Profile::CommonMarkX),
            ("bracketed_spans", self.0 == Profile::CommonMarkX),
            ("definition_lists", self.0 == Profile::CommonMarkX),
            ("emoji", self.0 != Profile::CommonMark),
            ("fancy_lists", self.0 == Profile::CommonMarkX),
            ("fenced_divs", self.0 == Profile::CommonMarkX),
            ("footnotes", self.0 != Profile::CommonMark),
            ("gfm_auto_identifiers", self.0 != Profile::CommonMark),
            ("implicit_header_references", self.0 == Profile::CommonMarkX),
            ("pipe_tables", self.0 != Profile::CommonMark),
            ("raw_attribute", self.0 == Profile::CommonMarkX),
            ("smart", self.0 == Profile::CommonMarkX),
            ("strikeout", self.0 != Profile::CommonMark),
            ("subscript", self.0 == Profile::CommonMarkX),
            ("superscript", self.0 == Profile::CommonMarkX),
            ("task_lists", false),
            ("tex_math_dollars", self.0 != Profile::CommonMark),
            ("tex_math_gfm", self.0 == Profile::Gfm),
            ("yaml_metadata_block", self.0 != Profile::CommonMark),
            ("autolink_bare_uris", self.0 == Profile::Gfm),
        ]);
        for override_ in &options.extensions {
            if let Some(value) = extensions.get_mut(override_.name.as_str()) {
                *value = override_.enabled;
            }
        }
        let mut renderer = Renderer {
            profile: self.0,
            extensions,
            out: String::new(),
            footnotes: Vec::new(),
        };
        renderer.blocks(&document.blocks, 0);
        renderer.finish_footnotes();
        while renderer.out.ends_with('\n') {
            renderer.out.pop();
        }
        renderer.out.push('\n');
        sink.write_main(renderer.out.as_bytes())
            .map_err(|e| FormatError::new(self.name(), format!("failed writing output: {e}")))
    }
}
impl CommonMarkWriter {
    fn name(&self) -> &'static str {
        match self.0 {
            Profile::CommonMark => "commonmark",
            Profile::CommonMarkX => "commonmark_x",
            Profile::Gfm => "gfm",
        }
    }
}

struct Renderer {
    profile: Profile,
    extensions: BTreeMap<&'static str, bool>,
    out: String,
    footnotes: Vec<String>,
}
impl Renderer {
    fn enabled(&self, name: &str) -> bool {
        self.extensions.get(name).copied().unwrap_or(false)
    }
    fn blocks(&mut self, blocks: &[Block], depth: usize) {
        for (i, b) in blocks.iter().enumerate() {
            if !self.out.is_empty() && !self.out.ends_with("\n\n") {
                self.out.push_str("\n\n");
            }
            match b {
                Block::Plain(xs) | Block::Para(xs) => self.inlines(xs),
                Block::Header(n, attr, xs) => {
                    let n = (*n).clamp(1, 6) as usize;
                    self.out.push_str(&"#".repeat(n));
                    self.out.push(' ');
                    self.inlines(xs);
                    self.attr(attr, true);
                }
                Block::HorizontalRule => self.out.push_str("---"),
                Block::CodeBlock(attr, text) => self.code_block(attr, text),
                Block::RawBlock(format, text)
                    if format.eq_ignore_ascii_case("html") && self.enabled("raw_html") =>
                {
                    self.out.push_str(text)
                }
                Block::BlockQuote(bs) => {
                    let mut nested = Renderer::nested(self);
                    nested.blocks(bs, depth + 1);
                    for line in nested.out.trim_end().lines() {
                        self.out.push_str("> ");
                        self.out.push_str(line);
                        self.out.push('\n');
                    }
                    self.out.pop();
                }
                Block::BulletList(items) => self.list(items, false, None, depth),
                Block::OrderedList(attrs, items) => self.list(items, true, Some(*attrs), depth),
                Block::DefinitionList(items) if self.enabled("definition_lists") => {
                    for (term, defs) in items {
                        self.inlines(term);
                        for def in defs {
                            self.out.push_str("\n:   ");
                            let start = self.out.len();
                            self.blocks(def, depth + 1);
                            for index in start..self.out.len() {
                                if self.out.as_bytes()[index] == b'\n' {
                                    self.out.insert(index + 1, ' ');
                                }
                            }
                        }
                    }
                }
                Block::Table(table) if self.enabled("pipe_tables") => self.table(table),
                Block::Div(attr, bs) if self.enabled("fenced_divs") => {
                    self.out.push_str("::: ");
                    self.attr(attr, false);
                    self.out.push('\n');
                    self.blocks(bs, depth + 1);
                    self.out.push_str("\n:::");
                }
                Block::Figure(_, caption, bs) => {
                    self.blocks(bs, depth + 1);
                    if !caption.long.is_empty() {
                        self.out.push_str("\n\n");
                        self.blocks(&caption.long, depth + 1);
                    }
                }
                Block::LineBlock(lines) => {
                    for line in lines {
                        self.out.push_str("| ");
                        self.inlines(line);
                        self.out.push('\n');
                    }
                    self.out.pop();
                }
                _ => {}
            }
            if i + 1 < blocks.len() {
                self.out.push_str("\n\n");
            }
        }
    }
    fn nested(parent: &Self) -> Self {
        Self {
            profile: parent.profile,
            extensions: parent.extensions.clone(),
            out: String::new(),
            footnotes: Vec::new(),
        }
    }
    fn list(
        &mut self,
        items: &[Vec<Block>],
        ordered: bool,
        attrs: Option<folio_core::model::ListAttributes>,
        depth: usize,
    ) {
        let mut rendered = Vec::new();
        for (n, item) in items.iter().enumerate() {
            let marker = if ordered {
                let a = attrs.unwrap();
                let number = a.start + n as i64;
                match a.delimiter {
                    ListNumberDelimiter::OneParen => format!("{number})"),
                    ListNumberDelimiter::TwoParens => format!("({number})"),
                    _ => format!("{number}."),
                }
            } else {
                "-".into()
            };
            let mut sub = Self::nested(self);
            sub.blocks(item, depth + 1);
            rendered.push((marker, sub.out.trim().to_owned()));
        }
        for (marker, body) in rendered {
            let prefix = "  ".repeat(depth);
            let body = body.trim_start();
            let (body, task) = if self.enabled("task_lists") {
                if let Some(t) = body
                    .strip_prefix("\\[x\\] ")
                    .or_else(|| body.strip_prefix("\\[ \\] "))
                    .or_else(|| body.strip_prefix("[x] "))
                    .or_else(|| body.strip_prefix("[ ] "))
                {
                    (
                        t,
                        Some(if body.starts_with("\\[x\\]") || body.starts_with("[x]") {
                            "[x] "
                        } else {
                            "[ ] "
                        }),
                    )
                } else {
                    (body, None)
                }
            } else {
                (body, None)
            };
            let continuation = format!("{}{} ", prefix, " ".repeat(marker.len()));
            for (line_index, line) in body.split('\n').enumerate() {
                if line_index == 0 {
                    self.out.push_str(&prefix);
                    self.out.push_str(&marker);
                    self.out.push(' ');
                    if let Some(task_marker) = task {
                        self.out.push_str(task_marker);
                    }
                } else {
                    self.out.push('\n');
                    self.out.push_str(&continuation);
                }
                self.out.push_str(line);
            }
            self.out.push('\n');
        }
        if !rendered_empty(items) {
            self.out.pop();
        }
    }
    fn code_block(&mut self, attr: &Attr, text: &str) {
        let max_ticks = text
            .lines()
            .map(max_consecutive_backticks)
            .max()
            .unwrap_or(0);
        let fence = "`".repeat((max_ticks + 1).max(3));
        self.out.push_str(&fence);
        if let Some(class) = attr.classes.first() {
            self.out.push_str(class);
        }
        self.out.push('\n');
        self.out.push_str(text);
        if !text.ends_with('\n') {
            self.out.push('\n');
        }
        self.out.push_str(&fence);
    }
    fn table(&mut self, table: &Table) {
        let headers = table.head.rows.first().map(|r| &r.cells[..]).unwrap_or(&[]);
        let extensions = self.extensions.clone();
        let profile = self.profile;
        let render_cells = |xs: &[folio_core::model::Cell]| {
            xs.iter()
                .map(|c| {
                    let mut r = Renderer {
                        profile,
                        extensions: extensions.clone(),
                        out: String::new(),
                        footnotes: Vec::new(),
                    };
                    r.blocks(&c.blocks, 0);
                    r.out.trim().replace('|', "\\\\|").replace('\n', " ")
                })
                .collect::<Vec<_>>()
        };
        let heads = render_cells(headers);
        self.out.push('|');
        for c in &heads {
            self.out.push(' ');
            self.out.push_str(c);
            self.out.push_str(" |");
        }
        self.out.push('\n');
        self.out.push('|');
        for col in 0..table.columns.len().max(heads.len()) {
            let align = table.columns.get(col).map(|x| x.alignment);
            self.out.push_str(match align {
                Some(folio_core::model::Alignment::Center) => " :---: |",
                Some(folio_core::model::Alignment::Right) => " ---: |",
                Some(folio_core::model::Alignment::Left) => " :--- |",
                _ => " --- |",
            });
        }
        for body in table.bodies.iter().flat_map(|b| b.body_rows.iter()) {
            self.out.push('\n');
            self.out.push('|');
            for c in render_cells(&body.cells) {
                self.out.push(' ');
                self.out.push_str(&c);
                self.out.push_str(" |");
            }
        }
    }
    fn attr(&mut self, attr: &Attr, header: bool) {
        if attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty() {
            return;
        }
        if self.enabled("attributes") {
            self.out.push_str(" {");
            if !attr.identifier.is_empty() {
                self.out.push('#');
                self.out.push_str(&attr.identifier);
            }
            for c in &attr.classes {
                self.out.push('.');
                self.out.push_str(c);
            }
            for (k, v) in &attr.key_values {
                self.out.push(' ');
                self.out.push_str(k);
                self.out.push_str("=\"");
                self.out.push_str(&v.replace('"', "\\\""));
                self.out.push('"');
            }
            self.out.push('}');
        } else if header && !attr.identifier.is_empty() && self.enabled("gfm_auto_identifiers") {
            let _ = attr;
        }
    }
    fn inlines(&mut self, xs: &[Inline]) {
        for x in xs {
            match x {
                Inline::Str(s) => self.text(s),
                Inline::Space => self.out.push(' '),
                Inline::SoftBreak => self.out.push('\n'),
                Inline::LineBreak => self.out.push_str("  \n"),
                Inline::Emph(v) => self.delimited(v, "*"),
                Inline::Strong(v) => self.delimited(v, "**"),
                Inline::Strikeout(v) if self.enabled("strikeout") => self.delimited(v, "~~"),
                Inline::Subscript(v) if self.enabled("subscript") => self.delimited(v, "~"),
                Inline::Superscript(v) if self.enabled("superscript") => self.delimited(v, "^"),
                Inline::Code(_, s) => {
                    let count = max_consecutive_backticks(s) + 1;
                    let ticks = "`".repeat(count.max(1));
                    self.out.push_str(&ticks);
                    if s.starts_with('`') || s.ends_with(' ') {
                        self.out.push(' ');
                    }
                    self.out.push_str(s);
                    if s.starts_with('`') || s.ends_with(' ') {
                        self.out.push(' ');
                    }
                    self.out.push_str(&ticks);
                }
                Inline::Math(kind, s)
                    if self.enabled("tex_math_dollars")
                        || (self.enabled("tex_math_gfm") && self.profile == Profile::Gfm) =>
                {
                    let d = if *kind == MathType::DisplayMath {
                        "$$"
                    } else {
                        "$"
                    };
                    self.out.push_str(d);
                    self.out.push_str(s);
                    self.out.push_str(d);
                }
                Inline::Link(_, label, target) => {
                    self.out.push('[');
                    self.inlines(label);
                    self.out.push_str("](");
                    let needs_angle_brackets = target.url.chars().any(|character| {
                        character.is_whitespace() || matches!(character, '(' | ')')
                    });
                    if needs_angle_brackets {
                        self.out.push('<');
                    }
                    self.out.push_str(&target.url.replace('>', "%3E"));
                    if needs_angle_brackets {
                        self.out.push('>');
                    }
                    if !target.title.is_empty() {
                        self.out.push_str(" \"");
                        self.out.push_str(&target.title.replace('"', "\\\""));
                        self.out.push('"');
                    }
                    self.out.push(')');
                }
                Inline::Image(_, label, target) => {
                    self.out.push_str("![");
                    self.inlines(label);
                    self.out.push_str("](");
                    self.out.push('<');
                    self.out.push_str(&target.url);
                    self.out.push_str(">)");
                }
                Inline::RawInline(format, text)
                    if format.eq_ignore_ascii_case("html") && self.enabled("raw_html") =>
                {
                    self.out.push_str(text)
                }
                Inline::RawInline(format, text) if self.enabled("raw_attribute") => {
                    self.code_span(text);
                    self.out.push_str(&format!("{{={format}}}"));
                }
                Inline::Note(bs) if self.enabled("footnotes") => {
                    let mut child = Self::nested(self);
                    child.blocks(bs, 0);
                    let idx = self.footnotes.len() + 1;
                    self.footnotes.push(child.out.trim().to_owned());
                    self.out.push_str(&format!("[^{idx}]"));
                }
                Inline::Span(_, v) => self.inlines(v),
                Inline::Quoted(_, v) => {
                    self.out.push('"');
                    self.inlines(v);
                    self.out.push('"');
                }
                Inline::Underline(v) | Inline::SmallCaps(v) => self.inlines(v),
                Inline::Cite(_, v) => self.inlines(v),
                Inline::RawInline(_, s) => self.text(s),
                _ => {}
            }
        }
    }
    fn code_span(&mut self, text: &str) {
        let ticks = "`".repeat(max_consecutive_backticks(text) + 1);
        self.out.push_str(&ticks);
        if text.starts_with('`') || text.ends_with(' ') {
            self.out.push(' ');
        }
        self.out.push_str(text);
        if text.starts_with('`') || text.ends_with(' ') {
            self.out.push(' ');
        }
        self.out.push_str(&ticks);
    }
    fn delimited(&mut self, xs: &[Inline], delimiter: &str) {
        self.out.push_str(delimiter);
        self.inlines(xs);
        self.out.push_str(delimiter);
    }
    fn text(&mut self, s: &str) {
        for c in s.chars() {
            if "\\`*_{}[]<>".contains(c) || (c == '|' && self.enabled("pipe_tables")) {
                self.out.push('\\');
            }
            self.out.push(c);
        }
    }
    fn finish_footnotes(&mut self) {
        for (i, note) in std::mem::take(&mut self.footnotes).into_iter().enumerate() {
            self.out.push_str(&format!("\n\n[^{}]: {}", i + 1, note));
        }
    }
}
fn rendered_empty(items: &[Vec<Block>]) -> bool {
    items.is_empty()
}

fn max_consecutive_backticks(text: &str) -> usize {
    let (mut longest, mut current) = (0, 0);
    for ch in text.chars() {
        if ch == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

/// The text of a named character reference such as `amp`.
pub(crate) fn decode_named_entity(name: &str) -> Option<String> {
    let reference = format!("&{name};");
    scan::decode_entity(&reference)
        .filter(|(_, length)| *length == reference.len())
        .map(|(text, _)| text)
}
