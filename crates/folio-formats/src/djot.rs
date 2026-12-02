//! Native writer for Djot, the lightweight document syntax, plus the
//! [`reader`].
//!
//! The implementation is intentionally typed: model constructors are handled
//! directly and unsupported structures follow Pandoc's text-oriented fallback.
mod reader;

pub use reader::DjotReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, MathType, QuoteType, Target,
};
use folio_core::resource::ConversionContext;

pub struct DjotWriter;

impl Writer for DjotWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        write_blocks(&document.blocks, &mut output, 0);
        while output.ends_with('\n') {
            output.pop();
        }
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("djot", format!("failed writing output: {error}")))
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, indent: usize) {
    for block in blocks {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, out),
            Block::Header(level, attr, inlines) => {
                write_attr(attr, out);
                out.push_str(&"#".repeat((*level as usize).clamp(1, 6)));
                out.push(' ');
                write_inlines(inlines, out);
            }
            Block::CodeBlock(attr, code) => {
                let language = attr.classes.first().map(String::as_str).unwrap_or("");
                let ticks = fence(code);
                out.push_str(&ticks);
                out.push_str(language);
                out.push('\n');
                out.push_str(code.trim_end_matches('\n'));
                out.push('\n');
                out.push_str(&ticks);
            }
            Block::BlockQuote(blocks) => {
                let mut body = String::new();
                write_blocks(blocks, &mut body, indent + 2);
                for line in body.lines() {
                    out.push_str("> ");
                    out.push_str(line);
                    out.push('\n');
                }
                if out.ends_with('\n') {
                    out.pop();
                }
            }
            Block::BulletList(items) => write_list(items, None, out, indent),
            Block::OrderedList(attributes, items) => {
                write_list(items, Some(*attributes), out, indent)
            }
            Block::HorizontalRule => out.push_str("---"),
            // Djot has no native Pandoc Figure/Table equivalent. Text content is
            // preserved rather than silently discarded.
            Block::Figure(_, caption, blocks) => {
                write_blocks(blocks, out, indent);
                if !caption.long.is_empty() {
                    write_blocks(&caption.long, out, indent);
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    write_inlines(term, out);
                    out.push_str("\n: ");
                    for definition in defs {
                        write_blocks(definition, out, indent + 2);
                    }
                }
            }
            Block::Div(attr, blocks) => {
                write_attr(attr, out);
                out.push_str(":::\n");
                write_blocks(blocks, out, indent);
                out.push_str("\n:::");
            }
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\\\n");
                    }
                    write_inlines(line, out);
                }
            }
            // Pandoc's Djot fallback renders tables as a pipe table without
            // modeled table attributes; retain readable cell text here.
            Block::Table(table) => {
                let rows = table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|b| b.intermediate_head.iter().chain(&b.body_rows)),
                    )
                    .chain(&table.foot.rows);
                for row in rows {
                    out.push('|');
                    for cell in &row.cells {
                        out.push(' ');
                        for b in &cell.blocks {
                            write_blocks(std::slice::from_ref(b), out, indent);
                        }
                        out.push_str(" | ");
                    }
                    out.push('\n');
                }
            }
            Block::RawBlock(_, text) => out.push_str(text),
        }
    }
}

fn write_list(
    items: &[Vec<Block>],
    ordered: Option<ListAttributes>,
    out: &mut String,
    indent: usize,
) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&" ".repeat(indent));
        if let Some(attr) = ordered {
            out.push_str(&format!("{}.", attr.start + index as i64));
        } else {
            out.push('-');
        }
        out.push(' ');
        let mut body = String::new();
        write_blocks(item, &mut body, 0);
        let mut lines = body.lines();
        if let Some(first) = lines.next() {
            out.push_str(first);
        }
        for line in lines {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&" ".repeat(indent + 2));
                out.push_str(line);
            }
        }
    }
}

fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => escape_text(text, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("\\\n"),
            Inline::Emph(children) => styled(children, "_", out),
            Inline::Strong(children) => styled(children, "*", out),
            Inline::Strikeout(children) => styled(children, "{--", out),
            Inline::Underline(children) => span(
                children,
                &Attr {
                    identifier: String::new(),
                    classes: vec!["underline".into()],
                    key_values: vec![],
                },
                out,
            ),
            Inline::Superscript(children) => styled(children, "^", out),
            Inline::Subscript(children) => styled(children, "~", out),
            Inline::SmallCaps(children) => span(
                children,
                &Attr {
                    identifier: String::new(),
                    classes: vec!["smallcaps".into()],
                    key_values: vec![],
                },
                out,
            ),
            Inline::Quoted(kind, children) => {
                let q = if *kind == QuoteType::SingleQuote {
                    "'"
                } else {
                    "\""
                };
                out.push_str(q);
                write_inlines(children, out);
                out.push_str(q);
            }
            Inline::Code(_, code) => {
                let ticks = fence(code);
                out.push_str(&ticks);
                out.push_str(code);
                out.push_str(&ticks);
            }
            Inline::Math(kind, text) => {
                if *kind == MathType::DisplayMath {
                    out.push_str("$$");
                    out.push_str(text);
                    out.push_str("$$");
                } else {
                    out.push_str("$` ");
                    out.push_str(text);
                    out.push_str(" `$");
                }
            }
            Inline::Link(attr, children, target) => {
                out.push('[');
                write_inlines(children, out);
                out.push_str("](");
                write_target(target, out);
                out.push(')');
                write_link_attr(attr, target, out);
            }
            Inline::Image(attr, children, target) => {
                out.push_str("![");
                write_inlines(children, out);
                out.push_str("](");
                write_target(target, out);
                out.push(')');
                write_attr(attr, out);
            }
            Inline::Span(attr, children) => span(children, attr, out),
            Inline::RawInline(_, text) => out.push_str(text),
            Inline::Note(blocks) => {
                out.push_str("^[");
                write_blocks(blocks, out, 0);
                out.push(']');
            }
            Inline::Cite(_, children) => write_inlines(children, out),
        }
    }
}
fn styled(children: &[Inline], marker: &str, out: &mut String) {
    out.push_str(marker);
    write_inlines(children, out);
    out.push_str(if marker == "{--" { "--}" } else { marker });
}
fn span(children: &[Inline], attr: &Attr, out: &mut String) {
    out.push('[');
    write_inlines(children, out);
    out.push(']');
    write_attr(attr, out);
}
fn write_attr(attr: &Attr, out: &mut String) {
    if attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty() {
        return;
    }
    out.push('{');
    let mut first = true;
    if !attr.identifier.is_empty() {
        out.push('#');
        escape_attr(&attr.identifier, out);
        first = false;
    }
    for class in &attr.classes {
        if !first {
            out.push(' ');
        }
        out.push('.');
        escape_attr(class, out);
        first = false;
    }
    for (key, value) in &attr.key_values {
        if !first {
            out.push(' ');
        }
        escape_attr(key, out);
        first = false;
        out.push_str("=\"");
        for c in value.chars() {
            if c == '\\' || c == '"' {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
    }
    out.push('}');
}
fn escape_attr(text: &str, out: &mut String) {
    for c in text.chars() {
        if matches!(c, '{' | '}' | '\\' | ' ') {
            out.push('\\');
        }
        out.push(c);
    }
}
fn write_link_attr(attr: &Attr, target: &Target, out: &mut String) {
    let mut attr = attr.clone();
    if !target.title.is_empty() {
        attr.key_values.push(("title".into(), target.title.clone()));
    }
    write_attr(&attr, out);
}
fn write_target(target: &Target, out: &mut String) {
    for c in target.url.chars() {
        if matches!(c, '(' | ')' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
}
fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        if matches!(
            c,
            '{' | '}' | '\\' | '[' | ']' | '*' | '_' | '~' | '^' | '`'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
}
fn fence(text: &str) -> String {
    let longest_run = text
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    "`".repeat((longest_run + 1).max(3))
}
