//! Native reader and writer for Textile syntax.
mod ascii;
mod category;
pub(crate) mod entities;
mod html;
mod reader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{
    Attr, Block, Document, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, Table,
    Target,
};
use folio_core::resource::ConversionContext;
pub use reader::{TextileReader, read};

pub struct TextileWriter;

impl Writer for TextileWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        write_blocks(&document.blocks, &mut output, 0);
        while output.ends_with("\n\n") {
            output.pop();
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("textile", format!("failed writing output: {error}")))
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, depth: usize) {
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 && !out.ends_with("\n\n") {
            out.push_str("\n\n");
        }
        match block {
            Block::Plain(xs) | Block::Para(xs) => {
                write_inlines(xs, out);
            }
            Block::Header(level, attr, xs) => {
                out.push_str(&format!("h{}{}.", (*level).clamp(1, 6), textile_attr(attr)));
                out.push(' ');
                write_inlines(xs, out);
            }
            Block::CodeBlock(attr, code) => {
                out.push_str("bc");
                out.push_str(&textile_attr(attr));
                out.push_str(".\n");
                out.push_str(code.trim_end_matches('\n'));
            }
            Block::BulletList(items) => write_list(
                items,
                false,
                ListAttributes {
                    start: 1,
                    style: ListNumberStyle::DefaultStyle,
                    delimiter: ListNumberDelimiter::DefaultDelim,
                },
                depth,
                out,
            ),
            Block::OrderedList(attrs, items) => write_list(items, true, *attrs, depth, out),
            Block::BlockQuote(children) => {
                out.push_str("bq. ");
                write_blocks(children, out, depth);
            }
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\\\n");
                    }
                    write_inlines(line, out);
                }
            }
            Block::HorizontalRule => out.push_str("---"),
            Block::Div(_, children) => write_blocks(children, out, depth),
            Block::RawBlock(format, text) if format == "html" => out.push_str(text),
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (i, (term, defs)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\n\n");
                    }
                    write_inlines(term, out);
                    for def in defs {
                        out.push_str("\n: ");
                        write_blocks(def, out, depth);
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

fn write_list(
    items: &[Vec<Block>],
    ordered: bool,
    attrs: ListAttributes,
    depth: usize,
    out: &mut String,
) {
    let bullet = if ordered {
        match attrs.style {
            ListNumberStyle::Decimal | ListNumberStyle::DefaultStyle | ListNumberStyle::Example => {
                "#"
            }
            ListNumberStyle::LowerAlpha => "a",
            ListNumberStyle::UpperAlpha => "A",
            ListNumberStyle::LowerRoman => "i",
            ListNumberStyle::UpperRoman => "I",
        }
    } else {
        "*"
    };
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&bullet.repeat(depth + 1));
        if ordered {
            out.push_str(&attrs.start.saturating_add(i as i64).to_string());
            out.push(' ');
        } else {
            out.push(' ');
        }
        if let Some(first) = item.first() {
            write_blocks(std::slice::from_ref(first), out, depth + 1);
        }
        for block in item.iter().skip(1) {
            out.push('\n');
            write_blocks(std::slice::from_ref(block), out, depth + 1);
        }
    }
}

fn write_table(table: &Table, out: &mut String) {
    let mut rows: Vec<(Vec<String>, bool)> = Vec::new();
    for row in &table.head.rows {
        rows.push((
            row.cells.iter().map(|c| cell_text(&c.blocks)).collect(),
            true,
        ));
    }
    for body in &table.bodies {
        for row in body.intermediate_head.iter().chain(body.body_rows.iter()) {
            rows.push((
                row.cells.iter().map(|c| cell_text(&c.blocks)).collect(),
                false,
            ));
        }
    }
    for row in &table.foot.rows {
        rows.push((
            row.cells.iter().map(|c| cell_text(&c.blocks)).collect(),
            false,
        ));
    }
    for (ri, (cells, header)) in rows.iter().enumerate() {
        if ri > 0 {
            out.push('\n');
        }
        for cell in cells {
            out.push('|');
            if *header {
                out.push_str("_. ");
            }
            out.push_str(cell);
        }
        out.push('|');
    }
}
fn cell_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    write_blocks(blocks, &mut out, 0);
    out
}

fn write_inlines(xs: &[Inline], out: &mut String) {
    for x in xs {
        match x {
            Inline::Str(s) => escape_text(s, out),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str("\\\\\n"),
            Inline::Emph(c) | Inline::Underline(c) => wrapped(c, "_", out),
            Inline::Strong(c) => wrapped(c, "*", out),
            Inline::Strikeout(c) => wrapped(c, "-", out),
            Inline::Superscript(c) => wrapped(c, "^", out),
            Inline::Subscript(c) => wrapped(c, "~", out),
            Inline::SmallCaps(c) => {
                out.push_str("<span style=\"font-variant: small-caps\">");
                write_inlines(c, out);
                out.push_str("</span>");
            }
            Inline::Quoted(_, c) | Inline::Cite(_, c) => write_inlines(c, out),
            Inline::Code(_, s) => {
                out.push('@');
                out.push_str(s);
                out.push('@');
            }
            Inline::Math(_, s) => {
                out.push_str("<span class=\"math\">");
                escape_text(s, out);
                out.push_str("</span>");
            }
            Inline::RawInline(f, s) if f == "textile" => out.push_str(s),
            Inline::RawInline(_, _) => {}
            Inline::Link(attr, c, target) => write_link(attr, c, target, out),
            Inline::Image(attr, alt, target) => write_image(attr, alt, target, out),
            Inline::Span(attr, c) => {
                out.push_str("%<");
                out.push_str(&textile_attr(attr));
                out.push_str("> ");
                write_inlines(c, out);
                out.push('%');
            }
            Inline::Note(_) => {}
        }
    }
}
fn wrapped(xs: &[Inline], marker: &str, out: &mut String) {
    out.push_str(marker);
    write_inlines(xs, out);
    out.push_str(marker);
}
fn write_link(attr: &Attr, xs: &[Inline], target: &Target, out: &mut String) {
    out.push('"');
    write_inlines(xs, out);
    out.push_str("\":");
    escape_target(&target.url, out);
    out.push_str(&textile_attr(attr));
}
fn write_image(attr: &Attr, xs: &[Inline], target: &Target, out: &mut String) {
    out.push('!');
    escape_target(&target.url, out);
    if !target.title.is_empty() {
        out.push('(');
        escape_text(&target.title, out);
        out.push(')');
    }
    out.push('!');
    let _ = xs;
    out.push_str(&textile_attr(attr));
}
fn textile_attr(attr: &Attr) -> String {
    let mut s = String::new();
    for class in &attr.classes {
        s.push_str(class);
    }
    if !attr.identifier.is_empty() {
        s.push('#');
        s.push_str(&attr.identifier);
    }
    if s.is_empty() {
        String::new()
    } else {
        format!("({s})")
    }
}
fn escape_target(s: &str, out: &mut String) {
    for c in s.chars() {
        if c == '!' || c == '"' || c == '(' || c == ')' {
            entity(c, out);
        } else {
            out.push(c);
        }
    }
}
fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        if "&<>|\\*".contains(c) {
            entity(c, out);
        } else {
            out.push(c);
        }
    }
}
fn entity(c: char, out: &mut String) {
    out.push_str(match c {
        '&' => "&amp;",
        '<' => "&lt;",
        '>' => "&gt;",
        '|' => "&#124;",
        '*' => "&#42;",
        '\\' => "&#92;",
        '!' => "&#33;",
        '"' => "&#34;",
        '(' => "&#40;",
        ')' => "&#41;",
        _ => "",
    });
}
