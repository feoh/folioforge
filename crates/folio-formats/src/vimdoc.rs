//! Native writer for Vim help files.
//!
//! Headings become tagged sections, and code is delimited with Vim's help-file
//! example markers. Raw constructs without a Vim help representation are emitted
//! as readable text rather than interpreted as editor commands.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, QuoteType};
use folio_core::resource::ConversionContext;

pub struct VimdocWriter;

impl Writer for VimdocWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        for block in &document.blocks {
            write_block(block, &mut output);
        }
        while output.ends_with('\n') {
            output.pop();
        }
        let output = options
            .template
            .render(document, &output, "vimdoc", options.standalone, escape_text)
            .map_err(|error| FormatError::new("vimdoc", error.to_string()))?;
        let mut output = output;
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("vimdoc", format!("failed writing output: {error}")))
    }
}

fn write_block(block: &Block, out: &mut String) {
    separate(out);
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, out),
        Block::Header(level, attr, inlines) => {
            let title = inline_text(inlines);
            let tag = if attr.identifier.is_empty() {
                make_tag(&title)
            } else {
                attr.identifier.clone()
            };
            let marker = if *level <= 1 { '=' } else { '-' };
            out.push_str(&marker.to_string().repeat(72));
            out.push('\n');
            out.push_str(&title);
            if !tag.is_empty() {
                let gap = 74usize
                    .saturating_sub(title.chars().count())
                    .saturating_sub(tag.chars().count() + 2)
                    .max(1);
                out.push_str(&" ".repeat(gap));
                out.push('*');
                out.push_str(&tag);
                out.push('*');
            }
        }
        Block::CodeBlock(_, code) => {
            out.push('>');
            for line in code.lines() {
                out.push('\n');
                out.push_str("    ");
                out.push_str(line);
            }
            out.push_str("\n<");
        }
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => {
            for (index, child) in blocks.iter().enumerate() {
                if index > 0 {
                    out.push_str("\n\n");
                }
                write_block(child, out);
            }
        }
        Block::BulletList(items) => write_list(items, false, out),
        Block::OrderedList(_, items) => write_list(items, true, out),
        Block::LineBlock(lines) => {
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                write_inlines(line, out);
            }
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                write_inlines(term, out);
                for definition in definitions {
                    out.push_str("\n\n    ");
                    write_blocks(definition, out);
                }
            }
        }
        Block::HorizontalRule => out.push_str(&"-".repeat(72)),
        Block::RawBlock(_, _) => {}
        Block::Table(table) => {
            let rows = table
                .head
                .rows
                .iter()
                .chain(
                    table
                        .bodies
                        .iter()
                        .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows)),
                )
                .chain(table.foot.rows.iter());
            for row in rows {
                for (index, cell) in row.cells.iter().enumerate() {
                    if index > 0 {
                        out.push_str("  ");
                    }
                    write_blocks(&cell.blocks, out);
                }
                out.push('\n');
            }
        }
        Block::Figure(_, caption, content) => {
            write_blocks(content, out);
            if !caption.long.is_empty() {
                out.push_str("\n\n");
                write_blocks(&caption.long, out);
            }
        }
    }
}

fn write_blocks(blocks: &[Block], out: &mut String) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            out.push_str("\n\n");
        }
        write_block(block, out);
    }
}

fn write_list(items: &[Vec<Block>], ordered: bool, out: &mut String) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if ordered {
            out.push_str(&(index + 1).to_string());
            out.push_str(". ");
        } else {
            out.push_str("- ");
        }
        write_blocks(item, out);
    }
}

fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(&escape_text(text)),
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push('\n'),
            Inline::Emph(children) | Inline::Underline(children) => styled(children, "_", out),
            Inline::Strong(children) | Inline::SmallCaps(children) => styled(children, "*", out),
            Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children) => write_inlines(children, out),
            Inline::Quoted(kind, children) => {
                out.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
                write_inlines(children, out);
                out.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
            }
            Inline::Cite(_, children) | Inline::Span(_, children) => write_inlines(children, out),
            Inline::Code(_, text) => out.push_str(text),
            Inline::Math(_, text) | Inline::RawInline(_, text) => out.push_str(&escape_text(text)),
            Inline::Link(_, children, target) => {
                write_inlines(children, out);
                if !target.url.is_empty() {
                    out.push(' ');
                    out.push_str(&target.url);
                }
            }
            Inline::Image(_, children, target) => {
                if !children.is_empty() {
                    write_inlines(children, out);
                } else {
                    out.push_str(&target.url);
                }
            }
            Inline::Note(blocks) => {
                out.push_str(" (note: ");
                write_blocks(blocks, out);
                out.push(')');
            }
        }
    }
}

fn styled(children: &[Inline], marker: &str, out: &mut String) {
    out.push_str(marker);
    write_inlines(children, out);
    out.push_str(marker);
}

fn inline_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    write_inlines(inlines, &mut text);
    text
}

fn make_tag(title: &str) -> String {
    let mut tag = String::new();
    let mut separator = false;
    for ch in title.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            if separator && !tag.is_empty() {
                tag.push('-');
            }
            tag.extend(ch.to_lowercase());
            separator = false;
        } else {
            separator = true;
        }
    }
    tag
}

fn escape_text(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn separate(out: &mut String) {
    while out.ends_with('\n') {
        out.pop();
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}
