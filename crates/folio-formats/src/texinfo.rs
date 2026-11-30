//! Native Texinfo writer.
//!
//! Headings become nodes and menus; raw blocks are omitted because they have no
//! safe, format-independent Texinfo representation.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;

pub struct TexinfoWriter;
impl Writer for TexinfoWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        let headers = headers(&document.blocks);
        let mut seen = std::collections::BTreeMap::<String, usize>::new();
        let nodes = headers
            .iter()
            .map(|(_, title, _)| {
                let base = title.clone();
                let count = seen.entry(base.clone()).or_default();
                *count += 1;
                if *count == 1 {
                    base
                } else {
                    format!("{base} {}", *count)
                }
            })
            .collect::<Vec<_>>();
        let mut header_index = 0;
        let title = document
            .metadata
            .get("title")
            .map(meta_text)
            .filter(|s| !s.is_empty());
        if options.standalone {
            output.push_str("\\input texinfo  @c -*-texinfo-*-\n");
            if let Some(title) = &title {
                output.push_str(&format!("@settitle {}\n\n", escape(title)));
            }
            output.push_str("@documentencoding UTF-8\n");
            if let Some(title) = &title {
                output.push_str(&format!(
                    "\n@ifnottex\n@paragraphindent 0\n@end ifnottex\n@titlepage\n@title {}\n",
                    escape(title)
                ));
                if let Some(author) = document.metadata.get("author") {
                    output.push_str(&format!("@author {}\n", escape(&meta_text(author))));
                }
                if let Some(date) = document.metadata.get("date") {
                    output.push_str(&format!("{}\n", escape(&meta_text(date))));
                }
                output.push_str("@end titlepage\n\n");
            }
            output.push_str("@node Top\n@top ");
            output.push_str(&escape(title.as_deref().unwrap_or("Top")));
            output.push_str("\n\n");
            if headers.iter().any(|(level, _, _)| *level == 1) {
                output.push_str("@menu\n");
                for (index, (level, title, _)) in headers.iter().enumerate() {
                    if *level == 1 {
                        let node = &nodes[index];
                        if node == title {
                            output.push_str(&format!("* {}::\n", escape(node)));
                        } else {
                            output.push_str(&format!("* {}: {}.\n", escape(title), escape(node)));
                        }
                    }
                }
                output.push_str("@end menu\n\n");
            }
        } else {
            output.push_str("@node Top\n@top Top\n\n");
        }
        write_blocks(
            &document.blocks,
            &mut output,
            &headers,
            &nodes,
            &mut header_index,
        );
        while output.ends_with('\n') {
            output.pop();
        }
        if options.standalone {
            output.push_str("\n\n@bye");
        }
        let mut output = options
            .template
            .render(document, &output, "texinfo", options.standalone, escape)
            .map_err(|error| FormatError::new("texinfo", error.to_string()))?;
        while output.ends_with('\n') {
            output.pop();
        }
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("texinfo", format!("failed writing output: {error}")))
    }
}
fn headers(blocks: &[Block]) -> Vec<(i64, String, folio_core::model::Attr)> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Header(l, a, t) => out.push((*l, inline_text(t), a.clone())),
            Block::BlockQuote(bs) | Block::Div(_, bs) => out.extend(headers(bs)),
            Block::BulletList(xs) | Block::OrderedList(_, xs) => {
                for x in xs {
                    out.extend(headers(x));
                }
            }
            _ => {}
        }
    }
    out
}
fn write_blocks(
    blocks: &[Block],
    out: &mut String,
    headers: &[(i64, String, folio_core::model::Attr)],
    nodes: &[String],
    hi: &mut usize,
) {
    for b in blocks {
        if !out.is_empty() && !out.ends_with('\n') {
            if matches!(b, Block::BulletList(_) | Block::OrderedList(_, _)) {
                out.push('\n');
            } else {
                out.push_str("\n\n");
            }
        }
        match b {
            Block::Header(level, _, ins) => {
                let title = inline_text(ins);
                let node = nodes.get(*hi).cloned().unwrap_or_else(|| title.clone());
                *hi += 1;
                out.push_str("@node ");
                out.push_str(&escape(&node));
                out.push('\n');
                out.push_str(match level {
                    1 => "@chapter ",
                    2 => "@section ",
                    3 => "@subsection ",
                    _ => "@subsubsection ",
                });
                out.push_str(&escape(&title));
                out.push('\n');
                let index = hi.saturating_sub(1);
                if *level == 1 {
                    let children = headers_below(headers, nodes, index);
                    if !children.is_empty() {
                        out.push_str("\n@menu\n");
                        for (title, node) in children {
                            if title == node {
                                out.push_str(&format!("* {}::\n", escape(&node)));
                            } else {
                                out.push_str(&format!(
                                    "* {}: {}.\n",
                                    escape(&title),
                                    escape(&node)
                                ));
                            }
                        }
                        out.push_str("@end menu\n\n");
                    }
                }
            }
            Block::Plain(ins) | Block::Para(ins) => write_inlines(ins, out),
            Block::CodeBlock(_, code) => {
                if out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("@verbatim\n");
                out.push_str(code);
                if !code.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("@end verbatim\n\n");
            }
            Block::BulletList(items) => write_list(items, false, out, headers, nodes, hi),
            Block::OrderedList(_, items) => write_list(items, true, out, headers, nodes, hi),
            Block::BlockQuote(bs) | Block::Div(_, bs) => write_blocks(bs, out, headers, nodes, hi),
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    write_inlines(line, out)
                }
            }
            Block::HorizontalRule => out.push_str("@* *"),
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    out.push_str("@table @asis\n@item ");
                    write_inlines(term, out);
                    for d in defs {
                        out.push('\n');
                        write_blocks(d, out, headers, nodes, hi);
                    }
                    out.push_str("\n@end table");
                }
            }
            Block::Table(table) => write_table(table, out),
            Block::Figure(_, cap, bs) => {
                write_blocks(bs, out, headers, nodes, hi);
                write_blocks(&cap.long, out, headers, nodes, hi);
            }
        }
    }
}
fn write_table(table: &folio_core::model::Table, out: &mut String) {
    let header = table.head.rows.first();
    let first_body_row = table
        .bodies
        .iter()
        .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
        .next();
    let column_count = header.or(first_body_row).map_or(0, |row| row.cells.len());
    out.push_str("@multitable");
    for column in 0..column_count {
        out.push_str(" {");
        if let Some(cell) = header
            .and_then(|row| row.cells.get(column))
            .or_else(|| first_body_row.and_then(|row| row.cells.get(column)))
        {
            write_table_cell(&cell.blocks, out);
        }
        out.push('}');
    }
    out.push_str(" \n");
    if let Some(header) = header {
        out.push_str("@headitem \n");
        for (index, cell) in header.cells.iter().enumerate() {
            if index > 0 {
                out.push_str("\n @tab ");
            }
            write_table_cell(&cell.blocks, out);
        }
    }
    for body in &table.bodies {
        for row in body.intermediate_head.iter().chain(&body.body_rows) {
            out.push_str("\n@item \n");
            for (index, cell) in row.cells.iter().enumerate() {
                if index > 0 {
                    out.push_str("\n @tab ");
                }
                write_table_cell(&cell.blocks, out);
            }
        }
    }
    for row in &table.foot.rows {
        out.push_str("\n@item \n");
        for (index, cell) in row.cells.iter().enumerate() {
            if index > 0 {
                out.push_str("\n @tab ");
            }
            write_table_cell(&cell.blocks, out);
        }
    }
    out.push_str("\n@end multitable");
}
fn write_table_cell(blocks: &[Block], out: &mut String) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            out.push_str(" @* ");
        }
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                write_inlines(inlines, out)
            }
            Block::CodeBlock(_, code) => {
                out.push_str("@code{");
                out.push_str(&escape(code));
                out.push('}');
            }
            _ => {}
        }
    }
}
fn headers_below(
    headers: &[(i64, String, folio_core::model::Attr)],
    nodes: &[String],
    index: usize,
) -> Vec<(String, String)> {
    let level = headers[index].0;
    headers
        .iter()
        .enumerate()
        .skip(index + 1)
        .take_while(|(_, h)| h.0 > level)
        .filter(|(_, h)| h.0 == level + 1)
        .map(|(i, h)| (h.1.clone(), nodes[i].clone()))
        .collect()
}
fn write_list(
    items: &[Vec<Block>],
    ordered: bool,
    out: &mut String,
    headers: &[(i64, String, folio_core::model::Attr)],
    nodes: &[String],
    hi: &mut usize,
) {
    out.push_str(if ordered {
        "@enumerate\n"
    } else {
        "@itemize\n"
    });
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            if out.ends_with('\n') {
                out.push('\n');
            } else {
                out.push_str("\n\n");
            }
        }
        out.push_str("@item\n");
        write_blocks(item, out, headers, nodes, hi);
        if !out.ends_with('\n') {
            out.push('\n');
        }
    }
    out.push_str(if ordered {
        "@end enumerate"
    } else {
        "@end itemize"
    });
}
fn write_inlines(xs: &[Inline], out: &mut String) {
    for x in xs {
        match x {
            Inline::Str(s) => out.push_str(&escape(s)),
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("@*\n"),
            Inline::Emph(c) => styled(c, "emph", out),
            Inline::Strong(c) => styled(c, "strong", out),
            Inline::Code(_, s) => {
                out.push_str("@code{");
                out.push_str(&escape(s));
                out.push('}');
            }
            Inline::Link(_, c, t) => {
                let label = t.url.strip_prefix('#');
                if let Some(id) = label {
                    let node = link_node(id);
                    out.push_str("@ref{");
                    out.push_str(&escape(&node));
                    let label = inline_text(c);
                    if label != node {
                        out.push_str(",,");
                        write_inlines(c, out);
                    }
                    out.push('}');
                } else {
                    write_inlines(c, out);
                    if !t.url.is_empty() {
                        out.push_str(" (@url{");
                        out.push_str(&escape(&t.url));
                        out.push_str("})");
                    }
                }
            }
            Inline::Image(_, c, _) => write_inlines(c, out),
            Inline::Quoted(_, c) => {
                out.push('`');
                write_inlines(c, out);
                out.push('\'');
            }
            Inline::Strikeout(c)
            | Inline::Underline(c)
            | Inline::Superscript(c)
            | Inline::Subscript(c)
            | Inline::SmallCaps(c)
            | Inline::Span(_, c)
            | Inline::Cite(_, c) => write_inlines(c, out),
            Inline::Math(_, s) | Inline::RawInline(_, s) => out.push_str(&escape(s)),
            Inline::Note(blocks) => {
                out.push_str("@footnote{");
                for (index, block) in blocks.iter().enumerate() {
                    if index > 0 {
                        out.push(' ');
                    }
                    match block {
                        Block::Plain(inlines) | Block::Para(inlines) => write_inlines(inlines, out),
                        Block::CodeBlock(_, code) => {
                            out.push_str("@code{");
                            out.push_str(&escape(code));
                            out.push('}');
                        }
                        _ => {}
                    }
                }
                out.push('}');
            }
        }
    }
}
fn styled(c: &[Inline], name: &str, out: &mut String) {
    out.push('@');
    out.push_str(name);
    out.push('{');
    write_inlines(c, out);
    out.push('}');
}
fn escape(s: &str) -> String {
    s.replace('@', "@@").replace('{', "@{").replace('}', "@}")
}
fn inline_text(xs: &[Inline]) -> String {
    let mut out = String::new();
    write_inlines(xs, &mut out);
    out
}
fn link_node(id: &str) -> String {
    id.split('-')
        .map(|s| {
            let mut c = s.chars();
            c.next()
                .map(|h| h.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn meta_text(m: &folio_core::model::MetaValue) -> String {
    match m {
        folio_core::model::MetaValue::String(s) => s.clone(),
        folio_core::model::MetaValue::Inlines(xs) => inline_text(xs),
        folio_core::model::MetaValue::List(xs) => {
            xs.iter().map(meta_text).collect::<Vec<_>>().join(", ")
        }
        _ => String::new(),
    }
}
