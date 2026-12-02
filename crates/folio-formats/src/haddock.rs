//! Native writer for Haddock documentation syntax, plus the [`reader`].
//!
//! Haddock links, emphasis and bird-track examples have local escaping rules;
//! unsupported raw blocks are omitted rather than emitted as source markup.

mod reader;

pub use reader::HaddockReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, QuoteType};
use folio_core::resource::ConversionContext;

pub struct HaddockWriter;

impl Writer for HaddockWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        write_blocks(&document.blocks, &mut output, options);
        while output.ends_with('\n') {
            output.pop();
        }
        let output = options
            .template
            .render(
                document,
                &output,
                "haddock",
                options.standalone,
                escape_text,
            )
            .map_err(|error| FormatError::new("haddock", error.to_string()))?;
        let mut output = output;
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("haddock", format!("failed writing output: {error}")))
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, options: &FormatOptions) {
    for block in blocks {
        separate(out);
        write_block(block, out, options);
    }
}

fn write_block(block: &Block, out: &mut String, options: &FormatOptions) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => {
            let mut paragraph = String::new();
            write_inlines(inlines, &mut paragraph);
            out.push_str(&wrap_paragraph(&paragraph, options));
        }
        Block::Header(level, attr, inlines) => {
            out.push_str(&"=".repeat((*level as usize).clamp(1, 6)));
            out.push(' ');
            write_inlines(inlines, out);
            if !attr.identifier.is_empty() {
                out.push('\n');
                out.push('#');
                out.push_str(&escape_identifier(&attr.identifier));
                out.push('#');
            }
        }
        Block::CodeBlock(_, code) => {
            for (index, line) in code.trim_end_matches('\n').split('\n').enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                out.push_str("> ");
                out.push_str(&escape_code(line));
            }
        }
        Block::DefinitionList(items) => {
            for (index, (term, definitions)) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str("\n\n");
                }
                out.push('[');
                write_inlines(term, out);
                out.push(']');
                for definition in definitions {
                    out.push('\n');
                    let mut rendered = String::new();
                    write_blocks(definition, &mut rendered, options);
                    for (line_index, line) in rendered.lines().enumerate() {
                        if line_index > 0 {
                            out.push('\n');
                        }
                        out.push_str("    ");
                        out.push_str(line);
                    }
                }
            }
        }
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => write_blocks(blocks, out, options),
        Block::BulletList(items) => write_list(items, false, out, options),
        Block::OrderedList(attributes, items) => {
            write_ordered_list(*attributes, items, out, options)
        }
        Block::LineBlock(lines) => {
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                out.push_str("> ");
                write_inlines(line, out);
            }
        }
        Block::HorizontalRule => {}
        Block::RawBlock(_, _) => {}
        Block::Table(_) | Block::Figure(_, _, _) => {}
    }
}

fn write_list(items: &[Vec<Block>], ordered: bool, out: &mut String, options: &FormatOptions) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if ordered {
            out.push_str(&format!("{}. ", index + 1));
        } else {
            out.push_str("* ");
        }
        let mut body = String::new();
        write_blocks(item, &mut body, options);
        out.push_str(&body.replace("\n", "\n  "));
    }
}

fn write_ordered_list(
    attributes: folio_core::model::ListAttributes,
    items: &[Vec<Block>],
    out: &mut String,
    options: &FormatOptions,
) {
    let _ = attributes;
    write_list(items, true, out, options);
}

fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(&escape_text(text)),
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push('\n'),
            Inline::Emph(children) => styled(children, "/", out),
            Inline::Strong(children) => styled(children, "__", out),
            Inline::Underline(children) | Inline::SmallCaps(children) => {
                write_inlines(children, out)
            }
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
            Inline::Code(_, text) => {
                out.push('@');
                out.push_str(&escape_code(text));
                out.push('@');
            }
            Inline::Math(_, text) | Inline::RawInline(_, text) => out.push_str(&escape_text(text)),
            Inline::Link(_, children, target) => {
                out.push('<');
                out.push_str(&escape_link_target(&target.url));
                if !children.is_empty() {
                    out.push(' ');
                    write_inlines(children, out);
                }
                out.push('>');
            }
            Inline::Image(_, children, target) => {
                if children.is_empty() {
                    out.push_str(&escape_text(&target.url));
                } else {
                    write_inlines(children, out);
                }
            }
            Inline::Note(blocks) => {
                out.push('(');
                let mut text = String::new();
                write_blocks(blocks, &mut text, &FormatOptions::default());
                out.push_str(&text);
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

fn wrap_paragraph(text: &str, options: &FormatOptions) -> String {
    if options.wrap != crate::writer::WrapMode::Auto || options.columns == 0 {
        return text.to_owned();
    }
    let mut output = String::new();
    let mut column = 0usize;
    for word in text.split_whitespace() {
        let width = word.chars().count();
        if column > 0 && column + 1 + width > options.columns {
            output.push('\n');
            column = 0;
        } else if column > 0 {
            output.push(' ');
            column += 1;
        }
        output.push_str(word);
        column += width;
    }
    output
}

fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, '\\' | '/' | '@') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn escape_code(text: &str) -> String {
    text.replace('\\', "\\\\").replace('@', "\\@")
}
fn escape_identifier(text: &str) -> String {
    text.replace('#', "\\#")
}
fn escape_link_target(text: &str) -> String {
    text.replace('>', "\\>")
}

fn separate(out: &mut String) {
    while out.ends_with('\n') {
        out.pop();
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}
