//! Native reader and writer for Jira wiki markup.
mod dialect;
mod entities;
mod inline;
mod reader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, QuoteType, Table};
use folio_core::resource::ConversionContext;
pub use reader::{JiraReader, MAX_SOURCE_BYTES, read, read_with_options};

pub struct JiraWriter;
impl Writer for JiraWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let (rendered_document, notes) = extract_notes(document);
        let mut output = String::new();
        write_blocks(&rendered_document.blocks, &mut output, 0)?;
        while output.ends_with("\n\n") {
            output.pop();
        }
        if !output.ends_with('\n') {
            output.push('\n');
        }
        for (index, note) in notes.iter().enumerate() {
            if index == 0 && !output.ends_with("\n\n") {
                output.push_str("\n\n");
            }
            output.push_str(&format!("\\[{}] ", index + 1));
            write_blocks(note, &mut output, 0)?;
        }
        if !notes.is_empty() {
            output.push('\n');
        }
        sink.write_main(output.as_bytes())
            .map_err(|e| FormatError::new("jira", format!("failed writing output: {e}")))
    }
}
fn extract_notes(document: &Document) -> (Document, Vec<Vec<Block>>) {
    let mut rendered = document.clone();
    let mut notes = Vec::new();
    replace_notes_in_blocks(&mut rendered.blocks, &mut notes);
    (rendered, notes)
}

fn replace_notes_in_blocks(blocks: &mut [Block], notes: &mut Vec<Vec<Block>>) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                replace_notes_in_inlines(inlines, notes);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    replace_notes_in_inlines(line, notes);
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => {
                replace_notes_in_blocks(inner, notes);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    replace_notes_in_blocks(item, notes);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    replace_notes_in_inlines(term, notes);
                    for definition in definitions {
                        replace_notes_in_blocks(definition, notes);
                    }
                }
            }
            Block::Table(table) => {
                replace_notes_in_blocks(&mut table.caption.long, notes);
                if let Some(short) = &mut table.caption.short {
                    replace_notes_in_inlines(short, notes);
                }
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head.iter_mut().chain(&mut body.body_rows)
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        replace_notes_in_blocks(&mut cell.blocks, notes);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    replace_notes_in_inlines(short, notes);
                }
                replace_notes_in_blocks(&mut caption.long, notes);
                replace_notes_in_blocks(content, notes);
            }
            Block::CodeBlock(_, _) | Block::HorizontalRule | Block::RawBlock(_, _) => {}
        }
    }
}

fn replace_notes_in_inlines(inlines: &mut Vec<Inline>, notes: &mut Vec<Vec<Block>>) {
    for inline in inlines {
        match inline {
            Inline::Note(blocks) => {
                notes.push(blocks.clone());
                *inline = Inline::RawInline("jira".into(), format!("[{}]", notes.len()));
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Cite(_, children) => replace_notes_in_inlines(children, notes),
            Inline::Link(_, children, _) | Inline::Image(_, children, _) => {
                replace_notes_in_inlines(children, notes);
            }
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Code(_, _)
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

fn write_blocks(blocks: &[Block], out: &mut String, depth: usize) -> Result<(), FormatError> {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0
            && depth == 0
            && !out.ends_with("\n\n")
            && !matches!(blocks[index - 1], Block::Header(..) | Block::CodeBlock(..))
            && !matches!(block, Block::Header(..))
        {
            out.push('\n');
        }
        match block {
            Block::Plain(v) | Block::Para(v) => {
                write_inlines(v, out);
                out.push('\n');
            }
            Block::Header(level, attr, v) => {
                out.push_str(&format!(
                    "h{}. {{anchor:{}}}",
                    (*level).clamp(1, 6),
                    attr.identifier
                ));
                write_inlines(v, out);
                out.push('\n');
            }
            Block::CodeBlock(attr, text) => {
                if let Some(lang) = attr.classes.first() {
                    out.push_str(&format!("{{code:{}}}\n", lang.replace('}', "\\}")));
                    out.push_str(text);
                    if !text.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("{code}\n");
                } else {
                    out.push_str("{noformat}\n");
                    out.push_str(text);
                    out.push_str("{noformat}\n");
                }
            }
            Block::BulletList(items) => write_list(items, false, out, depth)?,
            Block::OrderedList(_, items) => write_list(items, true, out, depth)?,
            Block::BlockQuote(inner) => {
                out.push_str("bq. ");
                write_blocks(inner, out, depth)?;
            }
            Block::Div(_, inner) => write_blocks(inner, out, depth)?,
            Block::LineBlock(lines) => {
                for line in lines {
                    write_inlines(line, out);
                    out.push_str("\\\\\n");
                }
            }
            Block::HorizontalRule => out.push_str("----\n"),
            Block::Table(t) => write_table(t, out)?,
            Block::Figure(_, caption, content) => {
                write_blocks(content, out, depth)?;
                if !caption.long.is_empty() {
                    write_blocks(&caption.long, out, depth)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, defs) in items {
                    write_inlines(term, out);
                    out.push('\n');
                    for def in defs {
                        out.push_str(": ");
                        write_blocks(def, out, depth + 1)?;
                    }
                }
            }
            Block::RawBlock(fmt, text) if fmt == "jira" => {
                out.push_str(text);
                out.push('\n');
            }
            Block::RawBlock(_, text) => {
                write_text(text, out);
                out.push('\n');
            }
        }
    }
    Ok(())
}
fn write_list(
    items: &[Vec<Block>],
    ordered: bool,
    out: &mut String,
    depth: usize,
) -> Result<(), FormatError> {
    let marker = if ordered { '#' } else { '*' };
    for item in items {
        out.push_str(&marker.to_string().repeat(depth + 1));
        out.push(' ');
        let start = out.len();
        write_blocks(item, out, depth + 1)?;
        if out.len() == start {
            out.push('\n');
        }
    }
    Ok(())
}
fn write_table(table: &Table, out: &mut String) -> Result<(), FormatError> {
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
        let header = table.head.rows.iter().any(|r| std::ptr::eq(r, row));
        for cell in &row.cells {
            if cell.row_span != 1 || cell.column_span != 1 {
                return Err(FormatError::new(
                    "jira",
                    "Jira tables cannot represent spanned cells",
                ));
            }
            out.push('|');
            if header {
                out.push('|');
            }
            out.push(' ');
            for (i, block) in cell.blocks.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                match block {
                    Block::Plain(v) | Block::Para(v) => write_inlines(v, out),
                    _ => write_blocks(std::slice::from_ref(block), out, 0)?,
                }
            }
            out.push(' ');
        }
        out.push_str(if header { "||\n" } else { "|\n" });
    }
    Ok(())
}
fn write_inlines(v: &[Inline], out: &mut String) {
    for (index, i) in v.iter().enumerate() {
        match i {
            Inline::Str(s) => {
                let previous_format = index > 0
                    && matches!(
                        v[index - 1],
                        Inline::Emph(_) | Inline::Underline(_) | Inline::Strong(_)
                    );
                let next_format = index + 1 < v.len()
                    && matches!(
                        v[index + 1],
                        Inline::Emph(_)
                            | Inline::Underline(_)
                            | Inline::Strong(_)
                            | Inline::Link(..)
                    );
                let text = if previous_format {
                    s.trim_start()
                } else {
                    s.as_str()
                };
                let text = if next_format { text.trim_end() } else { text };
                write_text(text, out);
            }
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push_str("\\\\"),
            Inline::Emph(c) | Inline::Underline(c) => {
                out.push_str("{_}");
                write_inlines(c, out);
                out.push_str("{_}");
            }
            Inline::Strong(c) => {
                out.push('*');
                write_inlines(c, out);
                out.push('*');
            }
            Inline::Strikeout(c) => {
                out.push('-');
                write_inlines(c, out);
                out.push('-');
            }
            Inline::Superscript(c) => {
                out.push('^');
                write_inlines(c, out);
                out.push('^');
            }
            Inline::Subscript(c) => {
                out.push('~');
                write_inlines(c, out);
                out.push('~');
            }
            Inline::SmallCaps(c) | Inline::Span(_, c) | Inline::Cite(_, c) => write_inlines(c, out),
            Inline::Quoted(QuoteType::SingleQuote, c) => {
                out.push('\'');
                write_inlines(c, out);
                out.push('\'');
            }
            Inline::Quoted(QuoteType::DoubleQuote, c) => {
                out.push('"');
                write_inlines(c, out);
                out.push('"');
            }
            Inline::Code(_, s) => {
                out.push_str("{{");
                out.push_str(s);
                out.push_str("}}");
            }
            Inline::Math(_, s) => {
                out.push_str("\\(");
                out.push_str(s);
                out.push_str("\\)");
            }
            Inline::RawInline(fmt, s) if fmt == "jira" => out.push_str(s),
            Inline::RawInline(_, s) => write_text(s, out),
            Inline::Link(_, label, target) => {
                out.push('[');
                write_inlines(label, out);
                out.push('|');
                out.push_str(&target.url.replace('|', "\\|").replace(']', "\\]"));
                out.push(']');
            }
            Inline::Image(_, label, target) => {
                out.push('!');
                out.push_str(&target.url.replace('|', "\\|"));
                if !label.is_empty() {
                    out.push('|');
                    write_inlines(label, out);
                }
                out.push('!');
            }
            Inline::Note(_) => {}
        }
    }
}
fn write_text(s: &str, out: &mut String) {
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '[' | ']' | '{' | '}' | '|' | '*' | '_' | '^' | '~'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json, registry::BufferedOutput};
    use folio_core::model::{Alignment, Attr, Cell, Row, TableBody, TableFoot, TableHead, Target};
    use folio_core::resource::ResourceOptions;
    fn render(doc: &Document) -> Result<String, FormatError> {
        let mut ctx = ConversionContext::new(ResourceOptions {
            input_base: ".".into(),
            allowed_roots: vec![],
            search_paths: vec![],
            quotas: Default::default(),
            source: None,
        })
        .unwrap();
        let mut sink = BufferedOutput::default();
        JiraWriter.write(doc, &FormatOptions::default(), &mut ctx, &mut sink)?;
        Ok(String::from_utf8(sink.main).unwrap())
    }
    #[test]
    fn oracle_fixture_empty() {
        let doc = json::decode(include_bytes!(
            "../../tests/compat/jira/writer/field-notes.json"
        ))
        .unwrap();
        assert_eq!(
            render(&doc).unwrap(),
            include_str!("../../tests/compat/jira/writer/field-notes.jira")
        );
        assert_eq!(render(&Document::empty()).unwrap(), "\n");
        assert!(
            json::decode(include_bytes!("../../tests/compat/jira/writer/empty.json"))
                .unwrap()
                .blocks
                .is_empty()
        );
    }
    #[test]
    fn double_pipe_table_headers_and_span_errors() {
        let cell = |s: &str, span| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: span,
            blocks: vec![Block::Plain(vec![Inline::Str(s.into())])],
        };
        let table = Table {
            attr: Attr::empty(),
            caption: folio_core::model::Caption {
                short: None,
                long: vec![],
            },
            columns: vec![],
            head: TableHead {
                attr: Attr::empty(),
                rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![cell("Name", 1), cell("State", 1)],
                }],
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![],
                body_rows: vec![Row {
                    attr: Attr::empty(),
                    cells: vec![cell("API", 1), cell("Ready", 1)],
                }],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
        };
        let mut doc = Document::empty();
        doc.blocks.push(Block::Table(Box::new(table.clone())));
        assert_eq!(
            render(&doc).unwrap(),
            "|| Name || State ||\n| API | Ready |\n"
        );
        let mut bad = table;
        bad.bodies[0].body_rows[0].cells[0].column_span = 2;
        doc.blocks = vec![Block::Table(Box::new(bad))];
        assert!(render(&doc).unwrap_err().message.contains("spanned cells"));
    }
    #[test]
    fn literal_markup_and_adjacent_label_link() {
        let doc = Document {
            api_version: vec![1, 23, 1, 2],
            metadata: Default::default(),
            blocks: vec![Block::Para(vec![
                Inline::Str("*literal* ".into()),
                Inline::Link(
                    Attr::empty(),
                    vec![Inline::Str("label".into())],
                    Target {
                        url: "https://example.test/?a=1&b=2".into(),
                        title: String::new(),
                    },
                ),
                Inline::Str(" {tail}".into()),
            ])],
            source_spans: Default::default(),
            media_references: vec![],
            media: Default::default(),
        };
        assert_eq!(
            render(&doc).unwrap(),
            "\\*literal\\*[label|https://example.test/?a=1&b=2] \\{tail\\}\n"
        );
    }
    #[test]
    fn code_blocks_use_jira_code_macro() {
        let mut doc = Document::empty();
        doc.blocks.push(Block::CodeBlock(
            Attr {
                identifier: String::new(),
                classes: vec!["rust".into()],
                key_values: vec![],
            },
            "let x = 1;".into(),
        ));
        assert_eq!(render(&doc).unwrap(), "{code:rust}\nlet x = 1;\n{code}\n");
    }
    #[test]
    fn empty_and_nested_list_items() {
        let doc = Document {
            api_version: vec![1, 23, 1, 2],
            metadata: Default::default(),
            blocks: vec![Block::BulletList(vec![
                vec![],
                vec![
                    Block::Plain(vec![Inline::Str("parent".into())]),
                    Block::BulletList(vec![vec![]]),
                ],
            ])],
            source_spans: Default::default(),
            media_references: vec![],
            media: Default::default(),
        };
        assert_eq!(render(&doc).unwrap(), "* \n* parent\n** \n");
    }
}
