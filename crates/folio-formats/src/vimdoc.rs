//! Native writer for Vim help files.
//!
//! Headings become tagged sections, and code is delimited with Vim's
//! help-file example markers. Text formatting has no counterpart and is
//! dropped.

use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::tex_layout::{Doc, concat, join, stack};
use crate::writer::{OrderedListCounter, WrapMode};
use folio_core::model::{
    Alignment, Attr, Block, Document, Inline, ListAttributes, ListNumberStyle, QuoteType, Row,
    Table,
};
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
        let mut renderer = Renderer {
            wrap: options.wrap,
            notes: Vec::new(),
        };
        let mut body = renderer.blocks(&document.blocks);
        body = body.above_blank(renderer.note_section());
        let width = (options.wrap == WrapMode::Auto).then_some(options.columns);
        let mut output = body.render(width);
        output.truncate(output.trim_end_matches('\n').len());
        let mut output = options
            .template
            .render(document, &output, "vimdoc", options.standalone, escape)
            .map_err(|error| FormatError::new("vimdoc", error.to_string()))?;
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("vimdoc", format!("failed writing output: {error}")))
    }
}

/// Length of the lines above headings.
const RULE_WIDTH: usize = 72;
/// Column at which tags end.
const TAG_COLUMN: usize = 74;

struct Renderer {
    wrap: WrapMode,
    notes: Vec<Doc>,
}

impl Renderer {
    fn blocks(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        for block in blocks {
            let rendered = self.block(block);
            result = result.above(rendered);
        }
        result
    }

    fn block(&mut self, block: &Block) -> Doc {
        match block {
            Block::Plain(inlines) => self.inlines(inlines),
            Block::Para(inlines) => self.inlines(inlines).then(Doc::blank()),
            Block::LineBlock(lines) => stack(lines.iter().map(|line| {
                if line.is_empty() {
                    Doc::empty()
                } else {
                    self.inlines(line)
                }
            })),
            Block::Header(level, attr, title) => self.heading(*level, attr, title),
            Block::CodeBlock(attr, text) => {
                let language = attr.classes.first().map_or("", String::as_str);
                let mut result = Doc::from(format!(">{language}")).then(Doc::cr());
                result.push(Doc::text(text).nest(4));
                result
                    .then(Doc::cr())
                    .then(Doc::from("<").flush())
                    .then(Doc::cr())
            }
            Block::RawBlock(format, text) if format == "vimdoc" => Doc::text(text),
            Block::RawBlock(..) => Doc::empty(),
            Block::HorizontalRule => rule(),
            Block::BlockQuote(children) => self
                .blocks(children)
                .chomp_blank()
                .nest(2)
                .then(Doc::blank()),
            Block::Div(_, children) | Block::Figure(_, _, children) => self.blocks(children),
            Block::BulletList(items) => {
                let markers = vec!["- ".to_owned(); items.len()];
                self.list(&markers, items)
            }
            Block::OrderedList(attributes, items) => {
                let markers = markers(*attributes, items.len());
                self.list(&markers, items)
            }
            Block::DefinitionList(items) => self.definition_list(items),
            Block::Table(table) => self.table(table),
        }
    }

    fn heading(&mut self, level: i64, attr: &Attr, title: &[Inline]) -> Doc {
        let title = if level == 3 {
            self.inlines(&capitalized(title))
        } else {
            self.inlines(title)
        };
        let title = title.nowrap();
        let tag = if attr.identifier.is_empty() {
            String::new()
        } else {
            format!("*{}*", attr.identifier)
        };
        let rule = match level {
            ..=1 => Doc::from("=".repeat(RULE_WIDTH)),
            2 => "-".repeat(RULE_WIDTH).into(),
            _ => Doc::empty(),
        };
        let gap = TAG_COLUMN
            .saturating_sub(title.render(None).chars().count() + tag.chars().count())
            .max(1);
        Doc::blank()
            .then(rule.above(title.then(format!("{}{tag}", " ".repeat(gap)))))
            .then(Doc::blank())
    }

    fn list(&mut self, markers: &[String], items: &[Vec<Block>]) -> Doc {
        let separator = if items.iter().all(|item| is_tight(item)) {
            Doc::cr()
        } else {
            Doc::blank()
        };
        let items: Vec<Doc> = items
            .iter()
            .zip(markers)
            .map(|(item, marker)| {
                self.blocks(item)
                    .chomp_blank()
                    .hang(marker.chars().count(), marker.as_str())
            })
            .collect();
        join(items, &separator).then(Doc::blank())
    }

    fn definition_list(&mut self, items: &[(Vec<Inline>, Vec<Vec<Block>>)]) -> Doc {
        let tight = items
            .iter()
            .all(|(_, definitions)| definitions.iter().all(|blocks| is_tight(blocks)));
        let separator = if tight { Doc::cr() } else { Doc::blank() };
        let items: Vec<Doc> = items
            .iter()
            .map(|(term, definitions)| {
                let term = self.inlines(term);
                let mut content = Doc::empty();
                for blocks in definitions {
                    let rendered = self.blocks(blocks);
                    content = content.above(rendered);
                }
                term.above(content.nest(4))
            })
            .collect();
        join(items, &separator).then(Doc::blank())
    }

    fn note_section(&mut self) -> Doc {
        let notes = std::mem::take(&mut self.notes);
        if notes.is_empty() {
            return Doc::empty();
        }
        let mut result = rule();
        for (index, note) in notes.into_iter().enumerate() {
            let tag = format!("*footnote{}*", index + 1);
            result = result.above_blank(Doc::from(format!("{tag:>TAG_COLUMN$}")).above(note));
        }
        result
    }

    fn table(&mut self, table: &Table) -> Doc {
        let caption = {
            let mut joined = Vec::new();
            for block in &table.caption.long {
                let mut inlines = match block {
                    Block::Plain(inlines) | Block::Para(inlines) => inlines.clone(),
                    Block::CodeBlock(attr, text) => vec![Inline::Code(attr.clone(), text.clone())],
                    _ => continue,
                };
                if !joined.is_empty() {
                    joined.push(Inline::LineBreak);
                }
                joined.append(&mut inlines);
            }
            self.inlines(&joined)
        };
        let rows: Vec<&Row> = table
            .bodies
            .iter()
            .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
            .chain(&table.foot.rows)
            .collect();
        let is_simple = table.head.rows.len() <= 1
            && table
                .bodies
                .iter()
                .all(|body| body.intermediate_head.is_empty())
            && table.foot.rows.is_empty()
            && table
                .head
                .rows
                .iter()
                .chain(rows.iter().copied())
                .flat_map(|row| &row.cells)
                .all(|cell| {
                    cell.row_span == 1
                        && cell.column_span == 1
                        && matches!(
                            cell.blocks.as_slice(),
                            [] | [Block::Plain(_) | Block::Para(_)]
                        )
                });
        let head: Vec<Doc> = table
            .head
            .rows
            .iter()
            .flat_map(|row| self.row(row))
            .collect();
        let body: Vec<Vec<Doc>> = rows.iter().map(|row| self.row(row)).collect();
        if !is_simple {
            return Doc::from("[TABLE]")
                .then(Doc::blank())
                .then(caption)
                .then(Doc::blank());
        }
        let content = simple_table(table, &head, &body);
        Doc::blank()
            .then(content.above_blank(caption).nest(4))
            .then(Doc::blank())
    }

    fn row(&mut self, row: &Row) -> Vec<Doc> {
        row.cells
            .iter()
            .map(|cell| self.blocks(&cell.blocks).chomp())
            .collect()
    }

    fn inlines(&mut self, inlines: &[Inline]) -> Doc {
        concat(
            inlines
                .iter()
                .map(|inline| self.inline(inline))
                .collect::<Vec<_>>(),
        )
    }

    fn inline(&mut self, inline: &Inline) -> Doc {
        match inline {
            Inline::Str(text) => Doc::text(&escape(text)),
            Inline::Space => Doc::space(),
            Inline::SoftBreak => match self.wrap {
                WrapMode::Preserve => Doc::cr(),
                WrapMode::Auto | WrapMode::None => Doc::space(),
            },
            Inline::LineBreak => Doc::cr(),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children)
            | Inline::Span(_, children) => self.inlines(children),
            Inline::Quoted(kind, children) => {
                let mark = match kind {
                    QuoteType::SingleQuote => "'",
                    QuoteType::DoubleQuote => "\"",
                };
                self.inlines(children).inside(mark, mark)
            }
            Inline::Code(_, text) => Doc::text(&format!("`{text}`")),
            Inline::Math(_, source) => Doc::text(&format!("`${}$`", source.trim())),
            Inline::RawInline(format, text) if format == "vimdoc" => Doc::text(text),
            Inline::RawInline(..) | Inline::Image(..) => Doc::empty(),
            Inline::Link(_, children, target) => {
                let address = target
                    .url
                    .strip_prefix("mailto:")
                    .unwrap_or(target.url.as_str());
                if address.contains([':', '@'])
                    && matches!(children.as_slice(), [Inline::Str(text)] if text == address)
                {
                    return Doc::text(address);
                }
                let content = self.inlines(children).nowrap();
                content.then(Doc::space()).then(Doc::text(address))
            }
            Inline::Note(content) => {
                let content = self.blocks(content);
                self.notes.push(content);
                Doc::space().then(format!("|footnote{}|", self.notes.len()))
            }
        }
    }
}

fn simple_table(table: &Table, head: &[Doc], body: &[Vec<Doc>]) -> Doc {
    let has_widths = table.columns.iter().any(|column| column.width.is_some());
    let count = table.columns.len();
    let widths: Vec<usize> = table
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let widest = body
                .iter()
                .map(Vec::as_slice)
                .chain([head])
                .filter_map(|row| row.get(index))
                .map(|cell| {
                    if has_widths {
                        cell.min_width()
                    } else {
                        cell.offset()
                    }
                })
                .max()
                .unwrap_or(0)
                + 2;
            if !has_widths {
                return widest;
            }
            // The indentation and the gaps take their share.
            let available = (RULE_WIDTH - 4).saturating_sub(3 * count) as f64;
            let width = column.width.unwrap_or(0.0).clamp(0.0, 1.0) * available;
            (width as usize).max(widest)
        })
        .collect();
    let lines = |cells: &[Doc], suffix: &str| -> Vec<String> {
        let columns: Vec<Vec<String>> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| {
                cell.render(has_widths.then_some(*width))
                    .split('\n')
                    .map(str::to_owned)
                    .collect()
            })
            .collect();
        let height = columns.iter().map(Vec::len).max().unwrap_or(0);
        (0..height)
            .map(|line| {
                let mut out = String::new();
                let last = columns
                    .iter()
                    .rposition(|column| line == 0 || line < column.len())
                    .unwrap_or(0);
                for (index, column) in columns.iter().enumerate().take(last + 1) {
                    if index > 0 {
                        out.push(' ');
                    }
                    let text = column.get(line).map_or("", String::as_str);
                    let gap = widths[index].saturating_sub(crate::layout::width(text));
                    let lead = match table.columns.get(index).map(|column| column.alignment) {
                        Some(Alignment::Right) => gap,
                        Some(Alignment::Center) => gap / 2,
                        _ => 0,
                    };
                    out.push_str(&" ".repeat(lead));
                    out.push_str(text);
                    if index < last {
                        out.push_str(&" ".repeat(gap - lead));
                    }
                }
                if line + 1 == height {
                    out.push_str(suffix);
                }
                out
            })
            .collect()
    };
    let head_lines = lines(head, " ~");
    let body_lines: Vec<Vec<String>> = body.iter().map(|row| lines(row, "")).collect();
    let is_multiline =
        has_widths || head_lines.len() > 1 || body_lines.iter().any(|row| row.len() > 1);
    let row_doc = |lines: &[String]| Doc::text(&lines.join("\n"));
    let separator = if is_multiline {
        Doc::blank()
    } else {
        Doc::cr()
    };
    let mut docs = Vec::new();
    if !head.is_empty() {
        docs.push(row_doc(&head_lines));
    }
    docs.extend(body_lines.iter().map(|row| row_doc(row)));
    if docs.len() == 1 && body.is_empty() {
        docs[0].push(Doc::blank());
    }
    join(docs, &separator)
}

fn rule() -> Doc {
    Doc::text(&" *".repeat(RULE_WIDTH / 2)).then(Doc::blank())
}

fn markers(attributes: ListAttributes, count: usize) -> Vec<String> {
    let style = match attributes.style {
        ListNumberStyle::Example => ListNumberStyle::Decimal,
        style => style,
    };
    let is_roman = matches!(
        style,
        ListNumberStyle::LowerRoman | ListNumberStyle::UpperRoman
    );
    let mut counter = OrderedListCounter::new(ListAttributes {
        style,
        ..attributes
    });
    let mut number = attributes.start;
    (0..count)
        .map(|_| {
            let mut marker = counter.next_marker();
            if is_roman && number <= 0 {
                // There is no Roman zero.
                marker.retain(|ch| !ch.is_ascii_digit() && ch != '-');
            }
            number = number.saturating_add(1);
            marker + " "
        })
        .collect()
}

fn is_tight(item: &[Block]) -> bool {
    match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            items.iter().all(|item| is_tight(item))
        }
        Some(_) => false,
    }
}

/// Upper-case text, leaving code as it is.
fn capitalized(inlines: &[Inline]) -> Vec<Inline> {
    let mut inlines = inlines.to_vec();
    for inline in &mut inlines {
        match inline {
            Inline::Str(text) => *text = text.to_uppercase(),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => *children = capitalized(children),
            _ => {}
        }
    }
    inlines
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{ad}' => {}
            '\u{2013}' => out.push_str("--"),
            '\u{2014}' => out.push_str("---"),
            '\u{2019}' => out.push('\''),
            '\u{2026}' => out.push_str("..."),
            _ => out.push(ch),
        }
    }
    out
}
