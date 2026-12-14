//! DokuWiki text writer; the reader lives in the `dokuwiki/` submodules.
mod blocks;
mod builder;
mod entities;
mod inlines;
mod links;
mod reader;
mod uri;

pub use reader::DokuWikiReader;

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use folio_core::model::{Block, Document, Inline, Table};
use folio_core::resource::ConversionContext;

pub struct DokuWikiWriter;

impl Writer for DokuWikiWriter {
    fn write(
        &self,
        document: &Document,
        _options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut renderer = Renderer {
            output: String::new(),
        };
        renderer.blocks(&document.blocks, 0)?;
        if !renderer.output.ends_with('\n') {
            renderer.output.push('\n');
        }
        sink.write_main(renderer.output.as_bytes())
            .map_err(|error| {
                FormatError::new("dokuwiki", format!("failed writing output: {error}"))
            })
    }
}

struct Renderer {
    output: String,
}

impl Renderer {
    fn blocks(&mut self, blocks: &[Block], depth: usize) -> Result<(), FormatError> {
        let mut first = true;
        for block in blocks {
            if !first {
                self.output.push_str("\n\n");
            }
            first = false;
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => self.inlines(inlines)?,
                Block::Header(level, _, inlines) => {
                    let level = (*level).clamp(1, 5) as usize;
                    let marks = "=".repeat(7 - level);
                    self.output.push_str(&marks);
                    self.output.push(' ');
                    self.inlines(inlines)?;
                    self.output.push(' ');
                    self.output.push_str(&marks);
                }
                Block::LineBlock(lines) => {
                    for (index, line) in lines.iter().enumerate() {
                        if index > 0 {
                            self.output.push_str("\\\\\n");
                        }
                        self.inlines(line)?;
                    }
                }
                Block::CodeBlock(_, code) => {
                    self.output.push_str("<code>\n");
                    self.output.push_str(code);
                    if !code.ends_with('\n') {
                        self.output.push('\n');
                    }
                    self.output.push_str("</code>");
                }
                Block::RawBlock(format, text) if format == "dokuwiki" => self.output.push_str(text),
                Block::RawBlock(_, _) => {}
                Block::BlockQuote(inner) => {
                    self.output.push_str("  ");
                    self.blocks(inner, depth + 1)?;
                }
                Block::BulletList(items) => self.list(items, depth, false, None)?,
                Block::OrderedList(attributes, items) => {
                    self.list(items, depth, true, Some(attributes))?
                }
                Block::DefinitionList(items) => {
                    for (index, (term, definitions)) in items.iter().enumerate() {
                        if index > 0 {
                            self.output.push_str("\n\n");
                        }
                        self.inlines(term)?;
                        self.output.push_str(" :: ");
                        for (n, definition) in definitions.iter().enumerate() {
                            if n > 0 {
                                self.output.push_str("\n\n");
                            }
                            self.blocks(definition, depth + 1)?;
                        }
                    }
                }
                Block::HorizontalRule => self.output.push_str("----"),
                Block::Table(table) => self.table(table)?,
                Block::Figure(_, caption, content) => {
                    self.blocks(content, depth)?;
                    if !caption.long.is_empty() {
                        self.output.push_str("\n\n");
                        self.blocks(&caption.long, depth)?;
                    }
                }
                Block::Div(_, inner) => self.blocks(inner, depth)?,
            }
        }
        Ok(())
    }

    fn list(
        &mut self,
        items: &[Vec<Block>],
        depth: usize,
        ordered: bool,
        attrs: Option<&folio_core::model::ListAttributes>,
    ) -> Result<(), FormatError> {
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.output.push('\n');
            }
            self.output.push_str(&"  ".repeat(depth + 1));
            let _ = attrs;
            self.output.push(if ordered { '-' } else { '*' });
            self.output.push(' ');
            for (block_index, block) in item.iter().enumerate() {
                if block_index > 0 {
                    self.output.push('\n');
                }
                self.blocks(std::slice::from_ref(block), depth + 1)?;
            }
        }
        Ok(())
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Result<(), FormatError> {
        for inline in inlines {
            match inline {
                Inline::Str(text) => self.text(text),
                Inline::Space => self.output.push(' '),
                Inline::SoftBreak => self.output.push('\n'),
                Inline::LineBreak => self.output.push_str("\\\\\n"),
                Inline::Emph(c) => self.marked(c, "//")?,
                Inline::Strong(c) => self.marked(c, "**")?,
                Inline::Underline(c) => self.marked(c, "__")?,
                Inline::Strikeout(c) => self.marked(c, "<del>")?,
                Inline::Superscript(c) => self.marked(c, "<sup>")?,
                Inline::Subscript(c) => self.marked(c, "<sub>")?,
                Inline::SmallCaps(c) => self.inlines(c)?,
                Inline::Quoted(_, c) | Inline::Span(_, c) | Inline::Cite(_, c) => {
                    self.inlines(c)?
                }
                Inline::Code(_, code) => {
                    self.output.push_str("''%%");
                    self.output.push_str(code);
                    self.output.push_str("%%''");
                }
                Inline::Math(_, formula) => {
                    self.output.push_str("<math>");
                    self.output.push_str(formula);
                    self.output.push_str("</math>");
                }
                Inline::RawInline(format, text) if format == "dokuwiki" => {
                    self.output.push_str(text)
                }
                Inline::RawInline(_, _) => {}
                Inline::Link(_, label, target) => {
                    if !label.is_empty()
                        && simple_link_label(label).as_deref() == Some(target.url.as_str())
                    {
                        self.inlines(label)?;
                    } else {
                        self.output.push_str("[[");
                        self.output.push_str(&target.url);
                        if !label.is_empty() {
                            self.output.push('|');
                            self.inlines(label)?;
                        }
                        self.output.push_str("]]");
                    }
                }
                Inline::Image(_, label, target) => {
                    self.output.push_str("{{");
                    self.output.push_str(&target.url);
                    if !label.is_empty() {
                        self.output.push('|');
                        self.inlines(label)?;
                    }
                    self.output.push_str("}}");
                }
                Inline::Note(_) => return Err(unsupported("inline note")),
            }
        }
        Ok(())
    }

    fn marked(&mut self, children: &[Inline], marker: &str) -> Result<(), FormatError> {
        self.output.push_str(marker);
        self.inlines(children)?;
        self.output.push_str(match marker {
            "<del>" => "</del>",
            "<sup>" => "</sup>",
            "<sub>" => "</sub>",
            _ => marker,
        });
        Ok(())
    }

    fn text(&mut self, text: &str) {
        self.output.push_str(text);
    }

    fn table(&mut self, table: &Table) -> Result<(), FormatError> {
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
        let mut first_row = true;
        for row in rows {
            if !first_row {
                self.output.push('\n');
            }
            first_row = false;
            let header = !table.head.rows.is_empty()
                && table.head.rows.iter().any(|head| std::ptr::eq(head, row));
            let delimiter = if header { '^' } else { '|' };
            self.output.push(delimiter);
            for cell in &row.cells {
                for block in &cell.blocks {
                    match block {
                        Block::Plain(i) | Block::Para(i) => self.inlines(i)?,
                        _ => self.blocks(std::slice::from_ref(block), 0)?,
                    }
                }
                self.output.push(delimiter);
            }
        }
        Ok(())
    }
}

fn simple_link_label(inlines: &[Inline]) -> Option<String> {
    let mut label = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) => label.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => label.push(' '),
            _ => return None,
        }
    }
    Some(label)
}

fn unsupported(description: impl Into<String>) -> FormatError {
    FormatError::new(
        "dokuwiki",
        format!("unsupported construct: {}", description.into()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::model::{Alignment, Attr, Cell, Row, TableBody, TableFoot, TableHead, Target};

    fn text(value: &str) -> Vec<Inline> {
        vec![Inline::Str(value.to_owned())]
    }

    #[test]
    fn namespace_link_literal_markup_and_empty_document() {
        let mut renderer = Renderer {
            output: String::new(),
        };
        renderer
            .inlines(&[
                Inline::Link(
                    Attr::empty(),
                    text("link"),
                    Target {
                        url: "wiki:guide".into(),
                        title: String::new(),
                    },
                ),
                Inline::Str(" [literal]".into()),
            ])
            .unwrap();
        assert_eq!(renderer.output, "[[wiki:guide|link]] [literal]");
        renderer.output.clear();
        renderer
            .inlines(&[Inline::Link(
                Attr::empty(),
                text("ReleaseNotes"),
                Target {
                    url: "ReleaseNotes".into(),
                    title: String::new(),
                },
            )])
            .unwrap();
        assert_eq!(renderer.output, "ReleaseNotes");
        renderer.output.clear();
        renderer
            .inlines(&[
                Inline::Str("literal <b>markup</b> ".into()),
                Inline::Code(Attr::empty(), "verbatim * [x]".into()),
                Inline::Link(
                    Attr::empty(),
                    text("next"),
                    Target {
                        url: "wiki:next".into(),
                        title: String::new(),
                    },
                ),
            ])
            .unwrap();
        assert_eq!(
            renderer.output,
            "literal <b>markup</b> ''%%verbatim * [x]%%''[[wiki:next|next]]"
        );
        let mut empty = Renderer {
            output: String::new(),
        };
        empty.blocks(&[], 0).unwrap();
        assert_eq!(empty.output, "");
    }

    #[test]
    fn lists_keep_empty_items_and_nested_indentation() {
        let mut renderer = Renderer {
            output: String::new(),
        };
        renderer
            .blocks(
                &[Block::BulletList(vec![
                    vec![
                        Block::Plain(text("outer")),
                        Block::BulletList(vec![vec![], vec![Block::Plain(text("inner"))]]),
                    ],
                    vec![],
                ])],
                0,
            )
            .unwrap();
        assert_eq!(renderer.output, "  * outer\n    * \n    * inner\n  * ");
    }

    #[test]
    fn ordered_lists_use_dokuwiki_numbering_markers() {
        let mut renderer = Renderer {
            output: String::new(),
        };
        let attributes = folio_core::model::ListAttributes {
            start: 3,
            style: folio_core::model::ListNumberStyle::Decimal,
            delimiter: folio_core::model::ListNumberDelimiter::Period,
        };
        renderer
            .list(
                &[vec![Block::Plain(text("item"))]],
                0,
                true,
                Some(&attributes),
            )
            .unwrap();
        assert_eq!(renderer.output, "  - item");
    }

    #[test]
    fn tables_distinguish_headers_and_body_cells() {
        let cell = |value: &str| Cell {
            attr: Attr::empty(),
            alignment: Alignment::Default,
            row_span: 1,
            column_span: 1,
            blocks: vec![Block::Plain(text(value))],
        };
        let row = |value: &str| Row {
            attr: Attr::empty(),
            cells: vec![cell(value)],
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
                rows: vec![row("heading")],
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: vec![],
                body_rows: vec![row("value")],
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: vec![],
            },
        };
        let mut renderer = Renderer {
            output: String::new(),
        };
        renderer.table(&table).unwrap();
        assert_eq!(renderer.output, "^heading^\n|value|");
    }

    #[test]
    fn raw_constructs_follow_pandocs_lossy_fallback() {
        let mut renderer = Renderer {
            output: String::new(),
        };
        renderer
            .inlines(&[
                Inline::Str("before".into()),
                Inline::RawInline("html".into(), "<b>discard?</b>".into()),
                Inline::Str("after".into()),
            ])
            .unwrap();
        assert_eq!(renderer.output, "beforeafter");
        renderer.output.clear();
        renderer
            .blocks(
                &[Block::RawBlock("html".into(), "<b>discard?</b>".into())],
                0,
            )
            .unwrap();
        assert_eq!(renderer.output, "");
    }
}
