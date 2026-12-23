//! Native ConTeXt writer for the modeled document AST.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, TopLevelDivision, Writer};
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
        write_blocks(
            &document.blocks,
            Headings {
                division: options.top_level_division,
                sections: true,
            },
            &mut body,
        );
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
/// How headings are written in the current container.
#[derive(Clone, Copy)]
struct Headings {
    division: Option<TopLevelDivision>,
    /// Sections open only at document level; elsewhere headings are commands.
    sections: bool,
}

impl Headings {
    const IN_NOTE: Self = Self {
        division: None,
        sections: false,
    };

    fn nested(self) -> Self {
        Self {
            sections: false,
            ..self
        }
    }

    fn command(self, level: i64, attr: &folio_core::model::Attr) -> String {
        let has_class = |name: &str| attr.classes.iter().any(|class| class == name);
        let depth = self
            .division
            .unwrap_or(TopLevelDivision::Default)
            .depth(level);
        let unlisted = has_class("unnumbered") && has_class("unlisted");
        match depth {
            ..=-1 => "part".into(),
            0 if unlisted => "title".into(),
            0 => "chapter".into(),
            _ => {
                let prefix = "sub".repeat(usize::try_from(depth - 1).unwrap_or(0).min(64));
                match self.division {
                    _ if unlisted => format!("{prefix}subject"),
                    None | Some(TopLevelDivision::Default) if self.sections => {
                        "sectionlevel".into()
                    }
                    None | Some(TopLevelDivision::Default) => String::new(),
                    _ => format!("{prefix}section"),
                }
            }
        }
    }
}

fn write_blocks(blocks: &[Block], headings: Headings, out: &mut String) {
    let mut sections: Vec<(i64, String)> = Vec::new();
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
                let command = headings.command(*level, attr);
                let number_options = if attr.classes.iter().any(|class| class == "unnumbered") {
                    ",number=no,incrementnumber=no"
                } else {
                    ""
                };
                if command.is_empty() {
                    // Pandoc's default has no command for a heading that
                    // cannot open a section.
                    out.push('\\');
                    continue;
                }
                let start = if headings.sections { "start" } else { "" };
                out.push_str(&format!("\\{start}{command}[title={{"));
                write_inlines(xs, out);
                out.push_str(&format!("}}{}{number_options}]", attr_ref(attr)));
                if headings.sections {
                    out.push_str("\n\n");
                    sections.push((*level, command));
                }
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
                write_blocks(bs, headings.nested(), out);
                out.push_str("\n\\stopblockquote");
            }
            Block::BulletList(items) => write_list(items, false, None, headings.nested(), out),
            Block::OrderedList(attrs, items) => {
                write_list(items, true, Some(attrs), headings.nested(), out)
            }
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
                    write_blocks(bs, headings.nested(), out);
                    out.push_str("\n\\stopalignment");
                } else {
                    write_blocks(bs, headings, out);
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
                        write_blocks(d, headings.nested(), out);
                    }
                    out.push_str("\n\\stopdescription");
                }
            }
            Block::Table(table) => write_table(table, headings.nested(), out),
            Block::Figure(_, caption, content) => {
                write_blocks(content, headings.nested(), out);
                if !caption.long.is_empty() {
                    out.push_str("\n\\startcaption\n");
                    write_blocks(&caption.long, headings.nested(), out);
                    out.push_str("\n\\stopcaption");
                }
            }
        }
    }
    while let Some((_, name)) = sections.pop() {
        if !out.ends_with("\n\n") {
            out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
        }
        out.push_str(&format!("\\stop{name}"));
    }
}
fn write_list(
    items: &[Vec<Block>],
    numbered: bool,
    attrs: Option<&folio_core::model::ListAttributes>,
    headings: Headings,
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
        write_blocks(item, headings, &mut content);
        out.push_str("\\item\n  ");
        out.push_str(content.trim());
        out.push('\n');
    }
    out.push_str(&format!("\\stop{env}"));
}
fn write_table(table: &folio_core::model::Table, headings: Headings, out: &mut String) {
    out.push_str("\\startplacetable[location=none]\n\\startxtable\n\\startxtablehead[head]\n");
    write_row_group(&table.head.rows, headings, out);
    out.push_str("\\stopxtablehead\n\\startxtablebody[body]\n");
    for body in &table.bodies {
        write_row_group(&body.intermediate_head, headings, out);
        write_row_group(&body.body_rows, headings, out);
    }
    out.push_str("\\stopxtablebody\n\\startxtablefoot[foot]\n");
    write_row_group(&table.foot.rows, headings, out);
    out.push_str("\\stopxtablefoot\n\\stopxtable\n\\stopplacetable");
}
fn write_row_group(rows: &[folio_core::model::Row], headings: Headings, out: &mut String) {
    if rows.is_empty() {
        return;
    }
    out.push_str("\\startxrowgroup[lastrow]\n");
    for row in rows {
        write_row(row, headings, out);
    }
    out.push_str("\\stopxrowgroup\n");
}
fn write_row(row: &folio_core::model::Row, headings: Headings, out: &mut String) {
    out.push_str("\\startxrow\n");
    for cell in &row.cells {
        out.push_str("\\startxcell ");
        let mut content = String::new();
        write_blocks(&cell.blocks, headings, &mut content);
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
                write_blocks(bs, Headings::IN_NOTE, out);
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
