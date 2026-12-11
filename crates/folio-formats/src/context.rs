//! Native ConTeXt writer for the modeled document AST.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, ListNumberDelimiter, ListNumberStyle, MathType};
use folio_core::resource::ConversionContext;

pub struct ContextWriter;
impl Writer for ContextWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut body = String::new();
        write_blocks(&document.blocks, &mut body);
        while body.ends_with('\n') {
            body.pop();
        }
        let output = options
            .template
            .render(document, &body, "context", options.standalone, escape)
            .map_err(|error| FormatError::new("context", error.to_string()))?;
        sink.write_main(format!("{}\n", output.trim_end_matches('\n')).as_bytes())
            .map_err(|error| FormatError::new("context", format!("failed writing output: {error}")))
    }
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        out.push_str(match c {
            '\\' => "\\backslash{}",
            '{' => "\\{",
            '}' => "\\}",
            '#' => "\\#",
            '$' => "\\$",
            '%' => "\\letterpercent{}",
            _ => {
                out.push(c);
                continue;
            }
        });
    }
    out
}
fn attr_ref(attr: &folio_core::model::Attr) -> String {
    if !attr.identifier.is_empty() {
        format!(",reference={{{}}}", escape(&attr.identifier))
    } else {
        String::new()
    }
}
fn write_blocks(blocks: &[Block], out: &mut String) {
    let mut sections: Vec<(i64, &'static str)> = Vec::new();
    for block in blocks {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str("\n\n");
        }
        match block {
            Block::Plain(xs) | Block::Para(xs) => write_inlines(xs, out),
            Block::Header(level, attr, xs) => {
                while sections
                    .last()
                    .is_some_and(|(open_level, _)| open_level >= level)
                {
                    let (_, name) = sections.pop().expect("section exists");
                    out.push_str(&format!("\\stop{name}\n\n"));
                }
                let title = inline_text(xs);
                let section = match level {
                    1 => "sectionlevel",
                    2 => "subsection",
                    3 => "subsubsection",
                    4 => "subsubsubsection",
                    5 => "subsubsubsubsection",
                    _ => "subsubsubsubsubsection",
                };
                let number_options = if attr.classes.iter().any(|class| class == "unnumbered") {
                    ",number=no,incrementnumber=no"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "\\start{section}[title={{{}}}{}{number_options}]\n\n",
                    title,
                    attr_ref(attr)
                ));
                sections.push((*level, section));
            }
            Block::CodeBlock(_, code) => {
                out.push_str("\\starttyping\n");
                out.push_str(code);
                if !code.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("\\stoptyping");
            }
            Block::BlockQuote(bs) => {
                out.push_str("\\startblockquote\n");
                write_blocks(bs, out);
                out.push_str("\n\\stopblockquote");
            }
            Block::BulletList(items) => write_list(items, false, None, out),
            Block::OrderedList(attrs, items) => write_list(items, true, Some(attrs), out),
            Block::LineBlock(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        out.push_str("\\\\\n");
                    }
                    write_inlines(line, out);
                }
            }
            Block::HorizontalRule => out.push_str("\\blackrule"),
            Block::Div(attr, bs) => {
                if attr.classes.iter().any(|c| c == "center") {
                    out.push_str("\\startalignment[center]\n");
                    write_blocks(bs, out);
                    out.push_str("\n\\stopalignment");
                } else {
                    write_blocks(bs, out);
                }
            }
            Block::RawBlock(format, text) if format == "context" => out.push_str(text),
            Block::RawBlock(_, _) => {}
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    out.push_str("\\startdescription{ ");
                    write_inlines(term, out);
                    out.push_str(" }\n");
                    for d in defs {
                        write_blocks(d, out);
                    }
                    out.push_str("\n\\stopdescription");
                }
            }
            Block::Table(table) => write_table(table, out),
            Block::Figure(_, caption, content) => {
                write_blocks(content, out);
                if !caption.long.is_empty() {
                    out.push_str("\n\\startcaption\n");
                    write_blocks(&caption.long, out);
                    out.push_str("\n\\stopcaption");
                }
            }
        }
    }
    while let Some((_, name)) = sections.pop() {
        out.push_str(&format!("\\stop{name}"));
    }
}
fn write_list(
    items: &[Vec<Block>],
    numbered: bool,
    attrs: Option<&folio_core::model::ListAttributes>,
    out: &mut String,
) {
    let env = if numbered { "enumerate" } else { "itemize" };
    out.push_str(&format!("\\start{env}"));
    if let Some(a) = attrs {
        let style = match a.style {
            ListNumberStyle::LowerRoman => "r",
            ListNumberStyle::UpperRoman => "R",
            ListNumberStyle::LowerAlpha => "a",
            ListNumberStyle::UpperAlpha => "A",
            ListNumberStyle::Example => "n",
            _ => "n",
        };
        let stopper = match a.delimiter {
            ListNumberDelimiter::OneParen => ")",
            ListNumberDelimiter::TwoParens => "))",
            _ => ".",
        };
        out.push_str(&format!("[{style},packed]"));
        out.push_str(&format!("[stopper={stopper}]"));
    }
    out.push('\n');
    for item in items {
        let mut content = String::new();
        write_blocks(item, &mut content);
        out.push_str("\\item\n  ");
        out.push_str(content.trim());
        out.push('\n');
    }
    out.push_str(&format!("\\stop{env}"));
}
fn write_table(table: &folio_core::model::Table, out: &mut String) {
    out.push_str("\\startplacetable[location=none]\n\\startxtable\n\\startxtablehead[head]\n");
    write_row_group(&table.head.rows, out);
    out.push_str("\\stopxtablehead\n\\startxtablebody[body]\n");
    for body in &table.bodies {
        write_row_group(&body.intermediate_head, out);
        write_row_group(&body.body_rows, out);
    }
    out.push_str("\\stopxtablebody\n\\startxtablefoot[foot]\n");
    write_row_group(&table.foot.rows, out);
    out.push_str("\\stopxtablefoot\n\\stopxtable\n\\stopplacetable");
}
fn write_row_group(rows: &[folio_core::model::Row], out: &mut String) {
    if rows.is_empty() {
        return;
    }
    out.push_str("\\startxrowgroup[lastrow]\n");
    for row in rows {
        write_row(row, out);
    }
    out.push_str("\\stopxrowgroup\n");
}
fn write_row(row: &folio_core::model::Row, out: &mut String) {
    out.push_str("\\startxrow\n");
    for cell in &row.cells {
        out.push_str("\\startxcell ");
        let mut content = String::new();
        write_blocks(&cell.blocks, &mut content);
        out.push_str(content.trim());
        out.push_str(" \\stopxcell\n");
    }
    out.push_str("\\stopxrow\n");
}
fn write_inlines(xs: &[Inline], out: &mut String) {
    for x in xs {
        match x {
            Inline::Str(s) => out.push_str(&escape(s)),
            Inline::Space => out.push(' '),
            Inline::SoftBreak => out.push('\n'),
            Inline::LineBreak => out.push_str("\\\\\n"),
            Inline::Emph(v) => wrap("em", v, out),
            Inline::Strong(v) => wrap("bold", v, out),
            Inline::Underline(v) => wrap("underbar", v, out),
            Inline::Strikeout(v) => wrap("strike", v, out),
            Inline::Superscript(v) => wrap("high", v, out),
            Inline::Subscript(v) => wrap("low", v, out),
            Inline::SmallCaps(v) => wrap("sc", v, out),
            Inline::Quoted(_, v) => {
                out.push('“');
                write_inlines(v, out);
                out.push('”');
            }
            Inline::Code(_, s) => {
                out.push_str("\\type{");
                out.push_str(&s.replace('}', "\\}").replace('{', "\\{"));
                out.push('}');
            }
            Inline::Math(MathType::DisplayMath, s) => {
                out.push_str(&format!("\\startformula {} \\stopformula", s))
            }
            Inline::Math(_, s) => out.push_str(&format!("\\math{{{s}}}")),
            Inline::RawInline(format, s) if format == "context" => out.push_str(s),
            Inline::RawInline(_, _) => {}
            Inline::Link(_, label, target) => {
                out.push_str("\\goto{");
                write_inlines(label, out);
                out.push_str("}[url(");
                out.push_str(&target.url.replace('#', "\\#"));
                out.push_str(")]");
            }
            Inline::Image(_, label, _) => write_inlines(label, out),
            Inline::Span(_, v) | Inline::Cite(_, v) => write_inlines(v, out),
            Inline::Note(bs) => {
                out.push_str("\\footnote{");
                write_blocks(bs, out);
                out.push('}');
            }
        }
    }
}
fn wrap(name: &str, children: &[Inline], out: &mut String) {
    out.push_str(&format!("\\{name}{{"));
    write_inlines(children, out);
    out.push('}');
}
fn inline_text(xs: &[Inline]) -> String {
    let mut s = String::new();
    write_inlines(xs, &mut s);
    s
}
