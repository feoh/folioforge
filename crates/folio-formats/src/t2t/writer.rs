//! Native txt2tags writer.
//!
//! txt2tags is line oriented: paragraphs are never wrapped, and everything
//! inside a list item or table cell has to fit the lines of that item.

use crate::layout::blocks::{all_rows, children, escape_uri, full_rows, row_sections};
use crate::layout::{Doc, text};
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::template;
use crate::writer::WrapMode;
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, MathType, QuoteType, Table, Target,
};
use folio_core::resource::ConversionContext;

pub struct T2tWriter;

impl Writer for T2tWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut writer = Context {
            preserve_breaks: options.wrap == WrapMode::Preserve,
            depth: 0,
            compact: false,
            in_cell: false,
        };
        let variables = template::begin(document, options, &mut writer)?;
        let mut output = writer.blocks(&document.blocks);
        if let Some(variables) = variables {
            output = template::fill("t2t", options, variables, text(&output))?;
        } else if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("t2t", format!("failed writing output: {error}")))
    }
}

#[derive(Clone, Copy)]
struct Context {
    preserve_breaks: bool,
    /// Lists around the current block, which set its indentation.
    depth: usize,
    /// Paragraphs inside a list of any kind are not set apart.
    compact: bool,
    /// A table cell is one line, so its blocks are always set apart.
    in_cell: bool,
}

impl template::FragmentWriter for Context {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(field(&Context::inlines(*self, inlines)))
    }
    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        Ok(field(&Context::blocks(*self, blocks)))
    }
}

/// A value for the template, without the blanks and line feeds at its end.
fn field(source: &str) -> Doc {
    text(source.trim_end_matches([' ', '\t', '\n']))
}

impl Context {
    fn blocks(self, blocks: &[Block]) -> String {
        merge_raw(blocks)
            .iter()
            .map(|block| self.block(block))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn block(self, block: &Block) -> String {
        // The last line of a paragraph leaves a blank line before the next
        // block, except in lists.
        let close = if self.compact { "" } else { "\n" };
        match block {
            Block::Plain(inlines) if !self.in_cell => self.text(inlines),
            Block::Plain(inlines) | Block::Para(inlines) => {
                format!("{}{close}", self.text(inlines))
            }
            Block::LineBlock(lines) => {
                let lines: Vec<String> = lines.iter().map(|line| self.inlines(line)).collect();
                format!("{}{close}", lines.join(self.line_break()))
            }
            Block::RawBlock(format, source) => {
                if format.eq_ignore_ascii_case("html") {
                    format!("\"\"\"\n{source}\n\"\"\"\n")
                } else {
                    String::new()
                }
            }
            Block::HorizontalRule => "\n--------------------\n".into(),
            Block::Header(level, _, inlines) => {
                let marks = "=".repeat(usize::try_from(*level).unwrap_or(0).min(512));
                format!(
                    "{marks} {} {marks}\n",
                    heading_inlines(inlines, self.preserve_breaks)
                )
            }
            Block::CodeBlock(_, code) => {
                let end = if code.ends_with('\n') { "" } else { "\n" };
                format!("```\n{code}{end}```\n")
            }
            Block::BlockQuote(blocks) | Block::Div(_, blocks) if self.in_cell => {
                self.spaced_blocks(blocks)
            }
            Block::BlockQuote(blocks) => self.blocks(blocks),
            Block::BulletList(items) => self.list("- ", items),
            Block::OrderedList(_, items) => self.list("+ ", items),
            Block::DefinitionList(items) => {
                let inner = self.nested();
                let mut lines = Vec::new();
                for (term, definitions) in items {
                    let contents: Vec<String> = definitions
                        .iter()
                        .map(|definition| {
                            format!(
                                "{}{}",
                                "  ".repeat(self.depth + 1),
                                inner.blocks(definition).trim_end()
                            )
                        })
                        .collect();
                    lines.push(format!(
                        "{}: **{}**\n{}",
                        "  ".repeat(self.depth),
                        inner.inlines(term),
                        contents.join("\n")
                    ));
                }
                format!("{}{close}", lines.join("\n"))
            }
            Block::Div(_, blocks) => format!("{}{close}", self.blocks(blocks)),
            // In a cell the caption is apart from the content even if its
            // paragraph is empty.
            Block::Figure(_, caption, content) if self.in_cell => {
                let contents = self.spaced_blocks(content);
                let is_alone = content.is_empty() || caption.long.is_empty();
                let caption = self.spaced_blocks(&caption.long);
                let separator = if is_alone { "" } else { "\n\n" };
                format!("{contents}{separator}{caption}")
            }
            Block::Figure(_, caption, content) => {
                let contents = self.blocks(content);
                if caption.long.is_empty() {
                    return format!("{contents}{close}");
                }
                let caption = self.blocks(&caption.long);
                let separator = if contents.is_empty() { "" } else { "\n" };
                format!("{contents}{separator}{caption}{close}{close}")
            }
            Block::Table(table) => self.table(table),
        }
    }

    fn text(self, inlines: &[Inline]) -> String {
        let contents = self.inlines(inlines);
        if self.compact {
            contents.trim_end().to_owned()
        } else {
            contents
        }
    }

    fn nested(self) -> Self {
        Self {
            depth: self.depth + 1,
            compact: !self.in_cell,
            ..self
        }
    }

    fn item(self, blocks: &[Block]) -> String {
        blocks
            .iter()
            .map(|block| self.block(block).trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A line break inside a paragraph.
    fn line_break(self) -> &'static str {
        if self.in_cell { "\n" } else { "\\\\\n" }
    }

    fn list(self, marker: &str, items: &[Vec<Block>]) -> String {
        let inner = self.nested();
        let lines: Vec<String> = items
            .iter()
            .map(|item| format!("{}{marker}{}", "  ".repeat(self.depth), inner.item(item)))
            .collect();
        let contents = lines.join("\n");
        if self.compact {
            contents.trim_end().to_owned()
        } else {
            format!("{contents}\n")
        }
    }

    fn table(self, table: &Table) -> String {
        let mut out = String::new();
        let caption = crate::wiki::blocks_to_inlines(&table.caption.long);
        if !caption.is_empty() {
            out.push_str(&self.inlines(&caption));
            out.push('\n');
        }
        if table.columns.is_empty() {
            // No column holds a cell: each row after the first head row is bare.
            let rows = all_rows(table).count() - usize::from(!table.head.rows.is_empty());
            out.push_str(&"||\n".repeat(rows));
            return out;
        }
        let skipped = usize::from(
            table
                .head
                .rows
                .first()
                .is_some_and(|row| row.cells.iter().all(|cell| cell.blocks.is_empty())),
        );
        let rows = self.cells(table, skipped);
        if rows.is_empty() {
            return out;
        }
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                rows.iter()
                    .map(|row| row[column].chars().count())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut lines = Vec::new();
        for row in &rows {
            let mut line = String::from("|");
            for ((cell, size), column) in row.iter().zip(&widths).zip(&table.columns) {
                let missing = size - cell.chars().count();
                let (left, right) = match column.alignment {
                    Alignment::Default => (0, missing),
                    Alignment::Left => (0, missing + 2),
                    Alignment::Right => (missing + 2, 0),
                    Alignment::Center => (missing / 2 + 2, missing - missing / 2 + 2),
                };
                line.push_str(&format!("{}{cell}{}|", " ".repeat(left), " ".repeat(right)));
            }
            lines.push(line);
        }
        out.push_str(&lines.join("\n"));
        out.push('\n');
        out
    }

    /// The rows as a full grid, with empty text where a span covers a slot.
    fn cells(self, table: &Table, skipped: usize) -> Vec<Vec<String>> {
        let count = table.columns.len();
        let mut result: Vec<Vec<String>> = Vec::new();
        for (index, section) in row_sections(table).into_iter().enumerate() {
            let skip = if index == 0 { skipped } else { 0 };
            for row in full_rows(count, section.iter().skip(skip)) {
                result.push(
                    row.into_iter()
                        .map(|cell| cell.map_or_else(String::new, |cell| self.cell(&cell.blocks)))
                        .collect(),
                );
            }
        }
        result
    }

    /// The blocks of a cell on one line, with the line breaks written out.
    fn cell(self, blocks: &[Block]) -> String {
        let inside = Self {
            compact: false,
            in_cell: true,
            ..self
        };
        inside.spaced_blocks(blocks).replace('\n', "\\\\ ")
    }

    fn spaced_blocks(self, blocks: &[Block]) -> String {
        merge_raw(blocks)
            .iter()
            .map(|block| {
                let source = self.block(block);
                match block {
                    Block::Figure(..) | Block::Div(..) | Block::BlockQuote(_) => source,
                    // Text without a paragraph loses the line break at its end.
                    Block::Plain(_) | Block::Para(_) => {
                        let ends = 1 + usize::from(matches!(block, Block::Plain(_)));
                        (0..ends)
                            .fold(source.as_str(), |rest, _| {
                                rest.strip_suffix('\n').unwrap_or(rest)
                            })
                            .to_owned()
                    }
                    _ => source.trim_end_matches('\n').to_owned(),
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn inlines(self, inlines: &[Inline]) -> String {
        inlines.iter().map(|inline| self.inline(inline)).collect()
    }

    fn enclosed(self, open: &str, inner: &[Inline], close: &str) -> String {
        format!("{open}{}{close}", self.inlines(inner))
    }

    fn inline(self, inline: &Inline) -> String {
        match inline {
            Inline::Str(source) => escape(source),
            Inline::Space => " ".into(),
            Inline::SoftBreak if self.preserve_breaks => "\n".into(),
            Inline::SoftBreak => " ".into(),
            Inline::LineBreak => self.line_break().into(),
            Inline::Emph(inner) => self.enclosed("//", inner, "//"),
            Inline::Strong(inner) => self.enclosed("**", inner, "**"),
            Inline::Underline(inner) => self.enclosed("__", inner, "__"),
            Inline::Strikeout(inner) => self.enclosed("--", inner, "--"),
            Inline::Superscript(inner) => self.enclosed("<sup>", inner, "</sup>"),
            Inline::Subscript(inner) => self.enclosed("<sub>", inner, "</sub>"),
            Inline::SmallCaps(inner) | Inline::Span(_, inner) | Inline::Cite(_, inner) => {
                self.inlines(inner)
            }
            Inline::Quoted(QuoteType::SingleQuote, inner) => self.enclosed("‘", inner, "’"),
            Inline::Quoted(QuoteType::DoubleQuote, inner) => self.enclosed("“", inner, "”"),
            Inline::Code(_, code) => format!("``{code}``"),
            Inline::Math(MathType::InlineMath, source) => format!("${source}$"),
            Inline::Math(MathType::DisplayMath, source) => format!("$${source}$$"),
            Inline::RawInline(format, source) => {
                if format.eq_ignore_ascii_case("html") {
                    format!("\"\"{source}\"\"")
                } else {
                    String::new()
                }
            }
            Inline::Link(_, inner, target) => self.link(inner, target),
            Inline::Image(attr, alt, target) => self.image(attr, alt, target),
            Inline::Note(blocks) => {
                if self.in_cell {
                    format!("({})", self.spaced_blocks(blocks).trim_start_matches(' '))
                } else {
                    format!("({})", self.blocks(blocks).trim())
                }
            }
        }
    }

    fn link(self, inner: &[Inline], target: &Target) -> String {
        if let [Inline::Str(label)] = inner {
            if target.url.starts_with("mailto:") {
                return format!("<{label}>");
            }
            if escape_uri(label) == target.url {
                return target.url.clone();
            }
        }
        let address = target.url.strip_prefix('/').unwrap_or(&target.url);
        format!("[{} {address}]", self.inlines(inner))
    }

    fn image(self, attr: &Attr, alt: &[Inline], target: &Target) -> String {
        let size = |name: &str| crate::wiki::pixels(attr, name);
        let size = match (size("width"), size("height")) {
            (Some(width), Some(height)) => format!("?{width}x{height}"),
            (Some(width), None) => format!("?{width}"),
            (None, Some(height)) => format!("?0x{height}"),
            (None, None) => String::new(),
        };
        let label = if target.title.is_empty() {
            self.inlines(alt)
        } else {
            target.title.clone()
        };
        let separator = if alt.is_empty() && target.title.is_empty() {
            ""
        } else {
            "|"
        };
        format!("[{}{size}{separator}{label}]", target.url)
    }
}

/// Join raw neighbours of one format into a single block.
fn merge_raw(blocks: &[Block]) -> Vec<Block> {
    let mut result: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        if let (Some(Block::RawBlock(format, first)), Block::RawBlock(other, second)) =
            (result.last_mut(), block)
            && format.eq_ignore_ascii_case(other)
        {
            first.push('\n');
            first.push_str(second);
        } else {
            result.push(block.clone());
        }
    }
    result
}

/// Headings do not take markup.
fn heading_inlines(inlines: &[Inline], preserve_breaks: bool) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(source) => out.push_str(&escape(source)),
            Inline::Code(_, source) | Inline::Math(_, source) => out.push_str(&escape(source)),
            Inline::SoftBreak if preserve_breaks => out.push('\n'),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Cite(citations, inner) => {
                for citation in citations {
                    out.push_str(&heading_inlines(&citation.prefix, preserve_breaks));
                    out.push_str(&heading_inlines(&citation.suffix, preserve_breaks));
                }
                out.push_str(&heading_inlines(inner, preserve_breaks));
            }
            Inline::Quoted(kind, inner) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ('‘', '’'),
                    QuoteType::DoubleQuote => ('“', '”'),
                };
                out.push(open);
                out.push_str(&heading_inlines(inner, preserve_breaks));
                out.push(close);
            }
            other => {
                if let Some(inner) = children(other) {
                    out.push_str(&heading_inlines(inner, preserve_breaks));
                }
            }
        }
    }
    out
}

/// Doubled characters that would start markup are passed through.
fn escape(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let mark = ["**", "//", "__", "--", "``"]
            .into_iter()
            .find(|mark| rest.starts_with(mark));
        if let Some(mark) = mark {
            out.push_str(&format!("%%{mark}%%"));
            rest = &rest[mark.len()..];
        } else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubled_marks_are_passed_through() {
        assert_eq!(escape("a---b"), "a%%--%%-b");
        assert_eq!(escape("http://x"), "http:%%//%%x");
    }
}
