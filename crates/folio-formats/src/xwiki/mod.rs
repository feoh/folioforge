//! Native writer for XWiki syntax.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, MathType, QuoteType};
use folio_core::resource::ConversionContext;

pub struct XwikiWriter;

impl Writer for XwikiWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        write_blocks(&document.blocks, &mut output);
        while output.ends_with('\n') {
            output.pop();
        }
        let output = options
            .template
            .render(
                document,
                &output,
                "xwiki",
                options.standalone && options.template.template.is_some(),
                escape_text,
            )
            .map_err(|error| FormatError::new("xwiki", error.to_string()))?;
        let mut output = output;
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("xwiki", format!("failed writing output: {error}")))
    }
}

fn separator(out: &mut String) {
    while out.ends_with('\n') {
        out.pop();
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}
fn write_blocks(blocks: &[Block], out: &mut String) {
    for block in blocks {
        separator(out);
        match block {
            Block::Plain(xs) | Block::Para(xs) => write_inlines(xs, out),
            Block::Header(level, _, xs) => {
                let marks = "=".repeat((*level).clamp(1, 6) as usize);
                out.push_str(&marks);
                out.push(' ');
                write_inlines(xs, out);
                out.push(' ');
                out.push_str(&marks);
            }
            Block::CodeBlock(_, code) => {
                out.push_str("{{code}}\n");
                out.push_str(code);
                if !code.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("{{/code}}");
            }
            Block::BlockQuote(children) => {
                out.push('>');
                let mut child = String::new();
                write_blocks(children, &mut child);
                out.push_str(&child.replace("\n", "\n>"));
            }
            Block::BulletList(items) => write_list(items, false, 1, out),
            Block::OrderedList(_, items) => write_list(items, true, 1, out),
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\\\\");
                    }
                    write_inlines(line, out);
                }
            }
            Block::HorizontalRule => out.push_str("----"),
            Block::Div(_, children) => write_blocks(children, out),
            Block::RawBlock(format, text) if format == "xwiki" => out.push_str(text),
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    write_inlines(term, out);
                    out.push_str("\n\n");
                    for def in defs {
                        write_blocks(def, out);
                    }
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|b| b.intermediate_head.iter().chain(&b.body_rows)),
                    )
                    .chain(table.foot.rows.iter())
                {
                    out.push_str("|=");
                    for (i, cell) in row.cells.iter().enumerate() {
                        if i > 0 {
                            out.push_str("|=");
                        }
                        write_blocks(&cell.blocks, out);
                    }
                    out.push_str("|\n");
                }
            }
            Block::Figure(_, caption, children) => {
                write_blocks(children, out);
                if !caption.long.is_empty() {
                    separator(out);
                    write_blocks(&caption.long, out);
                }
            }
        }
    }
}
fn write_list(items: &[Vec<Block>], ordered: bool, depth: usize, out: &mut String) {
    for item in items {
        if ordered {
            out.push_str(&"1".repeat(depth));
            out.push_str(". ");
        } else {
            out.push_str(&"*".repeat(depth));
            out.push_str(". ");
        }
        let mut nested = Vec::new();
        for block in item {
            match block {
                Block::Plain(xs) | Block::Para(xs) => {
                    write_inlines(xs, out);
                    out.push('\n');
                }
                Block::BulletList(children) => nested.push((false, children)),
                Block::OrderedList(_, children) => nested.push((true, children)),
                other => {
                    out.push('\n');
                    write_blocks(std::slice::from_ref(other), out);
                    out.push('\n');
                }
            }
        }
        if !nested.is_empty() {
            for (nested_ordered, children) in nested {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                write_list(children, nested_ordered, depth + 1, out);
            }
            out.push('\n');
        }
    }
    while out.ends_with('\n') {
        out.pop();
    }
}
fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(s) => out.push_str(&escape_text(s)),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("\\\\"),
            Inline::Emph(xs) | Inline::Underline(xs) => wrap(xs, "//", out),
            Inline::Strong(xs) | Inline::SmallCaps(xs) => wrap(xs, "**", out),
            Inline::Strikeout(xs) => wrap(xs, "--", out),
            Inline::Superscript(xs) => wrap(xs, "^^", out),
            Inline::Subscript(xs) => wrap(xs, ",,", out),
            Inline::Quoted(kind, xs) => {
                out.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
                write_inlines(xs, out);
                out.push(if *kind == QuoteType::SingleQuote {
                    '\''
                } else {
                    '"'
                });
            }
            Inline::Code(_, s) => {
                out.push_str("{{code}}");
                out.push_str(s);
                out.push_str("{{/code}}");
            }
            Inline::Math(MathType::InlineMath, s) | Inline::Math(MathType::DisplayMath, s) => {
                out.push_str("{{formula}}\\[ ");
                out.push_str(s);
                out.push_str(" \\]{{/formula}}");
            }
            Inline::RawInline(format, s) if format == "xwiki" => out.push_str(s),
            Inline::RawInline(_, _) => {}
            Inline::Link(_, label, target) => {
                out.push_str("[[");
                write_inlines(label, out);
                out.push_str(">>");
                out.push_str(&escape_target(&target.url));
                out.push_str("]]");
            }
            Inline::Image(_, label, target) => {
                out.push_str("[[image:");
                out.push_str(&escape_target(&target.url));
                if !label.is_empty() {
                    out.push_str("||alt=\"");
                    write_inlines(label, out);
                    out.push('"');
                }
                out.push_str("]]");
            }
            Inline::Cite(_, xs) | Inline::Span(_, xs) => write_inlines(xs, out),
            Inline::Note(blocks) => {
                out.push_str("{{footnote}}");
                let mut body = String::new();
                write_blocks(blocks, &mut body);
                out.push_str(body.trim());
                out.push_str("{{/footnote}}");
            }
        }
    }
}
fn wrap(xs: &[Inline], marker: &str, out: &mut String) {
    out.push_str(marker);
    write_inlines(xs, out);
    out.push_str(marker);
}
fn escape_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if matches!(
            c,
            '*' | '/' | '_' | '~' | '[' | ']' | '|' | '{' | '}' | '#' | '=' | '@'
        ) {
            out.push('~');
        }
        out.push(c);
    }
    out
}
fn escape_target(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if matches!(c, ']' | '>') {
            out.push('~');
        }
        out.push(c);
    }
    out
}
