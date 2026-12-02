//! Native txt2tags writer (Pandoc's `t2t` output format) and, in
//! [`reader`], the `t2t` input reader.
mod builder;
mod parser;
mod reader;
mod uri;

pub use reader::T2tReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MetaValue, Table};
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
        let mut output = String::new();
        if options.standalone {
            for key in ["title", "author", "date"] {
                if let Some(value) = document.metadata.get(key) {
                    output.push_str(&meta_text(value));
                }
                output.push('\n');
            }
            output.push('\n');
        }
        write_blocks(&document.blocks, &mut output, 0);
        while output.ends_with("\n\n") {
            output.pop();
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("t2t", format!("failed writing output: {error}")))
    }
}

fn meta_text(value: &MetaValue) -> String {
    match value {
        MetaValue::String(value) => value.clone(),
        MetaValue::Inlines(inlines) => inline_text(inlines),
        MetaValue::List(values) => values.iter().map(meta_text).collect::<Vec<_>>().join(", "),
        MetaValue::Bool(value) => value.to_string(),
        _ => String::new(),
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, depth: usize) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && !out.ends_with("\n\n") {
            if depth > 0
                && matches!(block, Block::BulletList(_) | Block::OrderedList(_, _))
                && matches!(blocks[index - 1], Block::Plain(_) | Block::Para(_))
            {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            } else {
                out.push_str("\n\n");
            }
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, out),
            Block::Header(level, _, inlines) => {
                let marks = "=".repeat((*level).clamp(1, 5) as usize);
                out.push_str(&marks);
                out.push(' ');
                write_inlines(inlines, out);
                out.push(' ');
                out.push_str(&marks);
            }
            Block::CodeBlock(_, text) => {
                out.push_str("```\n");
                out.push_str(text);
                if !text.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("```");
            }
            Block::BulletList(items) => write_list(items, false, depth, out),
            Block::OrderedList(_, items) => write_list(items, true, depth, out),
            Block::BlockQuote(children) => {
                for (i, child) in children.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    out.push_str("  ");
                    write_blocks(std::slice::from_ref(child), out, depth);
                }
            }
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    write_inlines(line, out);
                }
            }
            Block::HorizontalRule => out.push_str("--------------------"),
            Block::Div(_, children) => write_blocks(children, out, depth),
            Block::RawBlock(_, text) => {
                out.push_str("\"\"\"\n");
                out.push_str(text);
                if !text.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("\"\"\"");
            }
            Block::DefinitionList(items) => {
                for (i, (term, defs)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\n\n");
                    }
                    write_inlines(term, out);
                    for def in defs {
                        out.push_str("\n  ");
                        write_blocks(def, out, depth + 1);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                write_blocks(content, out, depth);
                if !caption.long.is_empty() {
                    out.push_str("\n\n");
                    write_blocks(&caption.long, out, depth);
                }
            }
            Block::Table(table) => write_table(table, out),
        }
    }
}

fn write_list(items: &[Vec<Block>], ordered: bool, depth: usize, out: &mut String) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&"  ".repeat(depth));
        out.push_str(if ordered { "+ " } else { "- " });
        write_blocks(item, out, depth + 1);
    }
}

fn write_table(table: &Table, out: &mut String) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for row in table
        .head
        .rows
        .iter()
        .chain(
            table
                .bodies
                .iter()
                .flat_map(|body| body.intermediate_head.iter().chain(body.body_rows.iter())),
        )
        .chain(table.foot.rows.iter())
    {
        rows.push(
            row.cells
                .iter()
                .map(|cell| {
                    inline_text(
                        &cell
                            .blocks
                            .iter()
                            .flat_map(|b| match b {
                                Block::Para(i) | Block::Plain(i) => i.clone(),
                                _ => Vec::new(),
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect(),
        );
    }
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push('|');
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push('|');
            }
            out.push_str(&cell.replace('|', "\\|"));
        }
        out.push('|');
    }
}

fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(s) => {
                let mut escaped = s.clone();
                for marker in ["//", "**", "__", "--", "^^", ",,", "''"] {
                    escaped = escaped.replace(marker, &format!("%%{marker}%%"));
                }
                out.push_str(&escaped);
            }
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push('\n'),
            Inline::Emph(xs) => wrapped(xs, "//", out),
            Inline::Strong(xs) => wrapped(xs, "**", out),
            Inline::Underline(xs) => wrapped(xs, "__", out),
            Inline::Strikeout(xs) => wrapped(xs, "--", out),
            Inline::Superscript(xs) => wrapped(xs, "^^", out),
            Inline::Subscript(xs) => wrapped(xs, ",,", out),
            Inline::SmallCaps(xs) => write_inlines(xs, out),
            Inline::Code(_, code) => {
                out.push_str("``");
                out.push_str(&code.replace('`', "\\`"));
                out.push_str("``");
            }
            Inline::Quoted(_, xs) => {
                out.push('"');
                write_inlines(xs, out);
                out.push('"');
            }
            Inline::Link(_, label, target) => {
                out.push('[');
                write_inlines(label, out);
                if !label.is_empty() {
                    out.push(' ');
                }
                out.push_str(&target.url);
                out.push(']');
            }
            Inline::Image(_, label, target) => {
                out.push('[');
                out.push_str(&target.url);
                if !label.is_empty() {
                    out.push(' ');
                    write_inlines(label, out);
                }
                out.push(']');
            }
            Inline::Span(_, xs) => write_inlines(xs, out),
            Inline::Cite(_, xs) => write_inlines(xs, out),
            Inline::Math(_, math) => {
                out.push_str("%%");
                out.push_str(math);
                out.push_str("%%");
            }
            Inline::RawInline(_, text) => out.push_str(text),
            Inline::Note(_) => {}
        }
    }
}
fn wrapped(inlines: &[Inline], mark: &str, out: &mut String) {
    out.push_str(mark);
    write_inlines(inlines, out);
    out.push_str(mark);
}
fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    write_inlines(inlines, &mut out);
    out
}
