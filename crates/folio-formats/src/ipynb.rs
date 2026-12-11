//! Pandoc-compatible Jupyter notebook writer.
//!
//! Pandoc's JSON AST has no representation for notebook outputs, execution
//! counts, cell IDs, or notebook metadata. As in Pandoc 3.14, this writer emits
//! the document as one Markdown cell and does not execute code.

mod json;
mod reader;
pub use reader::IpynbReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MathType, QuoteType};
use folio_core::resource::ConversionContext;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct IpynbWriter;

impl Writer for IpynbWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut cells = Vec::new();
        if !document.blocks.is_empty() {
            let mut source = String::new();
            markdown_blocks(&document.blocks, &mut source);
            while source.ends_with('\n') {
                source.pop();
            }
            if !source.is_empty() {
                if document.blocks.len() == 1
                    && matches!(
                        document.blocks.first(),
                        Some(Block::Plain(_) | Block::Para(_))
                    )
                {
                    source.push('\n');
                }
                let source = source
                    .split_inclusive('\n')
                    .map(Value::from)
                    .collect::<Vec<_>>();
                cells.push(json!({
                    "cell_type": "markdown",
                    "metadata": {},
                    "source": source,
                    "id": cell_id(),
                }));
            }
        }
        let output = json!({
            "cells": cells,
            "nbformat": 4,
            "nbformat_minor": 5,
            "metadata": {},
        });
        let mut bytes = serde_json::to_vec_pretty(&output).map_err(|error| {
            FormatError::new("ipynb", format!("failed to encode notebook: {error}"))
        })?;
        bytes.push(b'\n');
        sink.write_main(&bytes)
            .map_err(|error| FormatError::new("ipynb", format!("failed writing output: {error}")))
    }
}

fn cell_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let count = NEXT.fetch_add(1, Ordering::Relaxed) as u128;
    let value = time ^ ((std::process::id() as u128) << 64) ^ count;
    format!(
        "{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}",
        (value >> 96) as u32,
        (value >> 80) as u16,
        (value >> 68) as u16 & 0x0fff,
        (value >> 56) as u16 & 0x0fff,
        value as u64 & 0xffffffffffff
    )
}

fn markdown_blocks(blocks: &[Block], output: &mut String) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && !output.ends_with("\n\n") {
            output.push_str("\n\n");
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => markdown_inlines(inlines, output),
            Block::Header(level, _, inlines) => {
                output.push_str(&"#".repeat((*level).clamp(1, 6) as usize));
                output.push(' ');
                markdown_inlines(inlines, output);
            }
            Block::CodeBlock(attr, code) => {
                let fence = if code.contains("```") { "````" } else { "```" };
                output.push_str(fence);
                if let Some(language) = attr.classes.first() {
                    output.push(' ');
                    output.push_str(language);
                }
                output.push('\n');
                output.push_str(code);
                if !code.ends_with('\n') {
                    output.push('\n');
                }
                output.push_str(fence);
            }
            Block::RawBlock(format, text)
                if format == "html" || format == "html4" || format == "html5" =>
            {
                output.push_str(text)
            }
            Block::RawBlock(_, _) => {}
            Block::BlockQuote(inner) => {
                let mut nested = String::new();
                markdown_blocks(inner, &mut nested);
                for line in nested.lines() {
                    output.push_str("> ");
                    output.push_str(line);
                    output.push('\n');
                }
                if output.ends_with('\n') {
                    output.pop();
                }
            }
            Block::BulletList(items) => markdown_list(items, false, output),
            Block::OrderedList(_, items) => markdown_list(items, true, output),
            Block::HorizontalRule => output.push_str("---"),
            Block::Div(_, inner) => markdown_blocks(inner, output),
            Block::LineBlock(lines) => {
                for line in lines {
                    output.push('|');
                    markdown_inlines(line, output);
                    output.push('\n');
                }
                if output.ends_with('\n') {
                    output.pop();
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    markdown_inlines(term, output);
                    for blocks in definitions {
                        output.push_str("\n:   ");
                        markdown_blocks(blocks, output);
                    }
                }
            }
            Block::Table(_) | Block::Figure(_, _, _) => {}
        }
    }
}

fn markdown_list(items: &[Vec<Block>], ordered: bool, output: &mut String) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        output.push_str(if ordered { "1. " } else { "- " });
        let mut text = String::new();
        markdown_blocks(item, &mut text);
        output.push_str(text.trim_end());
    }
}

fn markdown_inlines(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => output.push_str(text),
            Inline::Space => output.push(' '),
            Inline::SoftBreak => output.push('\n'),
            Inline::LineBreak => output.push_str("  \n"),
            Inline::Emph(xs) => wrapped(xs, "*", output),
            Inline::Strong(xs) => wrapped(xs, "**", output),
            Inline::Strikeout(xs) => wrapped(xs, "~~", output),
            Inline::Underline(xs) | Inline::SmallCaps(xs) | Inline::Span(_, xs) => {
                markdown_inlines(xs, output)
            }
            Inline::Superscript(xs) => wrapped(xs, "^", output),
            Inline::Subscript(xs) => wrapped(xs, "~", output),
            Inline::Quoted(kind, xs) => {
                output.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
                markdown_inlines(xs, output);
                output.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
            }
            Inline::Code(_, text) => {
                output.push('`');
                output.push_str(text);
                output.push('`');
            }
            Inline::Math(kind, text) => {
                if *kind == MathType::DisplayMath {
                    output.push_str("$$");
                } else {
                    output.push('$');
                }
                output.push_str(text);
                if *kind == MathType::DisplayMath {
                    output.push_str("$$");
                } else {
                    output.push('$');
                }
            }
            Inline::RawInline(_, text) => output.push_str(text),
            Inline::Link(_, children, target) => {
                output.push('[');
                markdown_inlines(children, output);
                output.push_str("](");
                output.push_str(&target.url);
                output.push(')');
            }
            Inline::Image(_, alt, target) => {
                output.push_str("![");
                markdown_inlines(alt, output);
                output.push_str("](");
                output.push_str(&target.url);
                output.push(')');
            }
            Inline::Cite(_, children) => markdown_inlines(children, output),
            Inline::Note(_) => {}
        }
    }
}

fn wrapped(inlines: &[Inline], delimiter: &str, output: &mut String) {
    output.push_str(delimiter);
    markdown_inlines(inlines, output);
    output.push_str(delimiter);
}
