//! `longtable` output.

use super::engine::{Engine, Feature, braces};
use super::escape::label;
use crate::registry::CaptionPosition;
use crate::tex_layout::{Doc, stack};
use folio_core::model::{Alignment, Attr, Block, Cell, Inline, Row, Table};
use std::collections::BTreeMap;

struct Column {
    alignment: Alignment,
    width: f64,
    /// Whether the document gives a width, which may be zero.
    has_width: bool,
    span_width: f64,
}

struct Columns {
    specs: Vec<Column>,
    /// Whether cells are set as paragraphs of a fixed width.
    paragraphs: bool,
}

impl Engine<'_> {
    pub(super) fn table(&mut self, table: &Table) -> Doc {
        self.features.insert(Feature::Tables);
        let table = &fitted(table);
        let columns = columns_of(table);
        let (short, caption) = self.caption(&table.caption);
        let has_caption = !caption.is_empty() || !table.attr.identifier.is_empty();
        let head = self.rows(&table.head.rows, &columns, true);
        let rule = |name: &str| Doc::from(format!("\\{name}\\noalign{{}}"));

        let below = self.options.markup.table_caption_position == Some(CaptionPosition::Below);
        let mut result = Doc::from("\\begin{longtable}[]").then(column_spec(&columns));
        let mut last_line = Doc::empty();
        if has_caption {
            let mut line = caption.inside(Doc::from("\\caption").then(short).then("{"), "}");
            if !table.attr.identifier.is_empty() {
                line.push(format!("\\label{{{}}}", label(&table.attr.identifier)));
            }
            if below {
                last_line = Doc::from("\\tabularnewline").above(line);
            } else {
                line.push("\\tabularnewline");
                result = result.above(line);
            }
        }
        let repeats_head = has_caption && !below;
        result = result.above(rule("toprule"));
        if head.is_empty() {
            if repeats_head {
                result = result.above("\\endfirsthead");
            }
        } else {
            result = result.above(head.clone()).above(rule("midrule"));
            if repeats_head {
                // The repeated head must not repeat its notes.
                let repeated = without_notes(&table.head.rows);
                let repeated = self.rows(&repeated, &columns, true);
                result = result
                    .above("\\endfirsthead")
                    .above(rule("toprule"))
                    .above(repeated)
                    .above(rule("midrule"));
            }
        }
        result = result.above("\\endhead");

        let mut body = Doc::empty();
        for section in &table.bodies {
            for rows in [&section.intermediate_head, &section.body_rows] {
                let rows = self.rows(rows, &columns, false);
                body = body.above(rows);
            }
        }
        let foot = self.rows(&table.foot.rows, &columns, false);
        let foot = if foot.is_empty() {
            foot
        } else {
            rule("midrule").above(foot)
        };
        result = if self.slides.is_some() {
            // Tables on a slide never continue on another one.
            stack([result, body, foot, rule("bottomrule"), last_line])
        } else {
            stack([
                result,
                foot,
                rule("bottomrule"),
                last_line,
                "\\endlastfoot".into(),
                body,
            ])
        };
        result = result.above("\\end{longtable}");
        if has_caption {
            return result;
        }
        Doc::from("{\\def\\LTcaptype{none} % do not increment counter")
            .above(result)
            .above("}")
    }

    fn rows(&mut self, rows: &[Row], columns: &Columns, is_head: bool) -> Doc {
        let mut result = Doc::empty();
        // Columns still covered by a cell from an earlier row.
        let mut covered: BTreeMap<usize, i64> = BTreeMap::new();
        for (index, row) in rows.iter().enumerate() {
            // A span ends with the head, body or foot it is in.
            let rows_left = i64::try_from(rows.len() - index).unwrap_or(i64::MAX);
            let mut cells = Vec::new();
            let mut position = 0;
            for cell in &row.cells {
                let row_span = cell.row_span.min(rows_left);
                while covered.contains_key(&position) {
                    cells.push(Doc::empty());
                    position += 1;
                }
                let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                cells.push(self.cell(cell, position, (span, row_span), columns, is_head));
                for column in position..(position + span).min(columns.specs.len()) {
                    if row_span > 1 {
                        covered.insert(column, row_span);
                    }
                }
                position += span;
            }
            covered.retain(|_, rows| {
                *rows -= 1;
                *rows > 0
            });
            let mut line = Doc::empty();
            for (index, cell) in cells.into_iter().enumerate() {
                if index > 0 {
                    if !line.is_empty() {
                        line.push(Doc::space());
                    }
                    line.push("&");
                }
                if !cell.is_empty() {
                    if !line.is_empty() {
                        line.push(Doc::space());
                    }
                    line.push(cell);
                }
            }
            line.push(" \\\\");
            result = result.above(line);
        }
        result
    }

    fn cell(
        &mut self,
        cell: &Cell,
        position: usize,
        (span, row_span): (usize, i64),
        columns: &Columns,
        is_head: bool,
    ) -> Doc {
        let column = columns.specs.get(position);
        let own_alignment = match cell.alignment {
            Alignment::Default => column.map_or(Alignment::Default, |column| column.alignment),
            alignment => alignment,
        };
        let has_breaks = has_line_break(&cell.blocks);
        let has_width = column.is_some_and(|column| column.has_width);
        let needs_minipage = has_width
            && (is_head
                || has_breaks
                || cell
                    .blocks
                    .iter()
                    .any(|block| !matches!(block, Block::Plain(_) | Block::Para(_))));
        let mut content = self.with_table_cell(|engine| {
            if !has_width && has_breaks {
                let mut blocks = cell.blocks.clone();
                box_lines_in_blocks(&mut blocks);
                engine.blocks(&blocks)
            } else if needs_minipage {
                engine.minipage(|engine| engine.blocks(&cell.blocks))
            } else {
                engine.blocks(&cell.blocks)
            }
        });
        if needs_minipage {
            let ends_line = content.ends_line();
            let mut body = content.chomp_keeping_line_ends();
            if has_breaks {
                if ends_line {
                    body.push(Doc::cr());
                }
                body.push("\\strut");
            }
            let place = if is_head { "b" } else { "t" };
            content = Doc::from(format!(
                "\\begin{{minipage}}[{place}]{{\\linewidth}}\\{}",
                alignment_command(own_alignment)
            ))
            .above(body)
            .above("\\end{minipage}");
        }
        if row_span > 1 {
            // A given column width is one that the spanning cell can take.
            let width = if has_width { "=" } else { "*" };
            let align = match column.map(|column| column.alignment) {
                Some(Alignment::Right) => "\\raggedright\\arraybackslash ",
                Some(Alignment::Center) => "\\centering\\arraybackslash ",
                _ => "",
            };
            self.features.insert(Feature::MultiRow);
            content = Doc::from(format!("\\multirow{{{}}}{{{width}}}", row_span))
                .then(content.inside(format!("{{{align}"), "}"));
        }
        if span > 1 {
            let last = position + span;
            let spec = if columns.paragraphs {
                let width: f64 = columns
                    .specs
                    .iter()
                    .skip(position)
                    .take(span)
                    .map(|column| column.span_width)
                    .sum();
                format!(
                    ">{{\\{}\\arraybackslash}}p{{(\\linewidth - {}\\tabcolsep) * \\real{{{width:.4}}} + {}\\tabcolsep}}",
                    alignment_command(own_alignment),
                    2 * columns.specs.len().saturating_sub(1),
                    2 * (span - 1),
                )
            } else {
                alignment_letter(own_alignment).to_owned()
            };
            let left = if position == 0 { "@{}" } else { "" };
            let right = if last >= columns.specs.len() {
                "@{}"
            } else {
                ""
            };
            content = Doc::from(format!("\\multicolumn{{{span}}}{{{left}{spec}{right}}}{{%"))
                .then(Doc::cr())
                .then(content)
                .then("}");
        }
        content
    }
}

/// The table as Pandoc's annotated table lays it out: a span stops short of a
/// column that a cell above covers and ends with its group of rows, a cell
/// without a free column is dropped, and empty cells fill a short row.
fn fitted(table: &Table) -> Table {
    let count = table.columns.len();
    let mut table = table.clone();
    fit_rows(&mut table.head.rows, count);
    // A table without columns has no heading to set.
    if count == 0 {
        table.head.rows.clear();
    }
    for body in &mut table.bodies {
        fit_rows(&mut body.intermediate_head, count);
        fit_rows(&mut body.body_rows, count);
    }
    fit_rows(&mut table.foot.rows, count);
    table
}

pub(crate) fn fit_rows(rows: &mut [Row], count: usize) {
    // Rows for which each column is still covered from above.
    let mut covered: BTreeMap<usize, i64> = BTreeMap::new();
    let row_count = rows.len();
    for (index, row) in rows.iter_mut().enumerate() {
        let rows_left = i64::try_from(row_count - index).unwrap_or(i64::MAX);
        let mut cells = Vec::new();
        let mut position = 0;
        let mut asked_cells = std::mem::take(&mut row.cells).into_iter();
        while position < count {
            if covered.contains_key(&position) {
                position += 1;
                continue;
            }
            let mut cell = asked_cells.next().unwrap_or_else(|| Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: Vec::new(),
            });
            let asked = usize::try_from(cell.column_span).unwrap_or(1).max(1);
            let span = (position..count)
                .take(asked)
                .take_while(|column| !covered.contains_key(column))
                .count();
            cell.column_span = i64::try_from(span).unwrap_or(1);
            cell.row_span = cell.row_span.min(rows_left);
            if cell.row_span > 1 {
                for column in position..position + span {
                    covered.insert(column, cell.row_span);
                }
            }
            position += span;
            cells.push(cell);
        }
        row.cells = cells;
        covered.retain(|_, rows| {
            *rows -= 1;
            *rows > 0
        });
    }
}

fn columns_of(table: &Table) -> Columns {
    let natural = table.columns.iter().all(|column| column.width.is_none());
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
        .chain(&table.foot.rows);
    let simple = natural
        && rows.flat_map(|row| &row.cells).all(|cell| {
            matches!(
                cell.blocks.as_slice(),
                [] | [Block::Plain(_) | Block::Para(_)]
            ) && !has_line_break(&cell.blocks)
        });
    let count = table.columns.len().max(1);
    let even = 1.0 / count as f64;
    let mut specs = table
        .columns
        .iter()
        .map(|column| {
            let explicit_width = column.width.filter(|width| width.is_finite());
            Column {
                alignment: column.alignment,
                width: if natural {
                    even
                } else {
                    explicit_width.unwrap_or(0.0)
                },
                has_width: column.width.is_some(),
                span_width: if natural {
                    even
                } else {
                    explicit_width.unwrap_or(even)
                },
            }
        })
        .collect::<Vec<_>>();
    specs.resize_with(count, || Column {
        alignment: Alignment::Left,
        width: even,
        has_width: false,
        span_width: even,
    });
    Columns {
        specs,
        paragraphs: !simple,
    }
}

fn column_spec(columns: &Columns) -> Doc {
    if !columns.paragraphs {
        let letters: String = columns
            .specs
            .iter()
            .map(|column| alignment_letter(column.alignment))
            .collect();
        return braces(format!("@{{}}{letters}@{{}}").into());
    }
    let gaps = 2 * columns.specs.len().saturating_sub(1);
    let specs = columns.specs.iter().map(|column| {
        Doc::from(format!(
            ">{{\\{}\\arraybackslash}}p{{(\\linewidth - {gaps}\\tabcolsep) * \\real{{{:.4}}}}}",
            alignment_command(column.alignment),
            column.width
        ))
    });
    Doc::from("{@{}").above(stack(specs).nest(2)).then("@{}}")
}

fn alignment_letter(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Right => "r",
        Alignment::Center => "c",
        Alignment::Left | Alignment::Default => "l",
    }
}

fn alignment_command(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Right => "raggedleft",
        Alignment::Center => "centering",
        Alignment::Left | Alignment::Default => "raggedright",
    }
}

/// Whether a line breaks anywhere in the blocks, however deep.
fn has_line_break(blocks: &[Block]) -> bool {
    let mut found = false;
    crate::xml_doc::walk_blocks(blocks, &mut |_| {}, &mut |inline| {
        found |= *inline == Inline::LineBreak;
    });
    found
}

/// Set broken lines as stacked boxes, for a cell without a width to break them
/// in. Tables in it no longer have line breaks then.
fn box_lines_in_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                box_lines(inlines);
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(box_lines),
            Block::BlockQuote(children) | Block::Div(_, children) => box_lines_in_blocks(children),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter_mut().for_each(|item| box_lines_in_blocks(item));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    box_lines(term);
                    definitions
                        .iter_mut()
                        .for_each(|definition| box_lines_in_blocks(definition));
                }
            }
            Block::Figure(_, caption, children) => {
                box_lines_in_blocks(&mut caption.long);
                box_lines_in_blocks(children);
            }
            Block::Table(table) => {
                box_lines_in_blocks(&mut table.caption.long);
                let bodies = table
                    .bodies
                    .iter_mut()
                    .flat_map(|body| body.intermediate_head.iter_mut().chain(&mut body.body_rows));
                let rows = table.head.rows.iter_mut().chain(bodies);
                for row in rows.chain(&mut table.foot.rows) {
                    for cell in &mut row.cells {
                        box_lines_in_blocks(&mut cell.blocks);
                    }
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

fn box_lines(inlines: &mut Vec<Inline>) {
    for inline in inlines.iter_mut() {
        if let Inline::Note(blocks) = inline {
            box_lines_in_blocks(blocks);
        } else if let Inline::Image(_, children, _) = inline {
            box_lines(children);
        } else if let Some(children) = super::engine::children_of_mut(inline) {
            box_lines(children);
        }
    }
    if !inlines.contains(&Inline::LineBreak) {
        return;
    }
    // Several breaks in a row count as one.
    let mut lines: Vec<&[Inline]> = Vec::new();
    for line in inlines.split(|inline| *inline == Inline::LineBreak) {
        if lines.is_empty() || !line.is_empty() {
            lines.push(line);
        }
    }
    let raw = |text: &str| Inline::RawInline("latex".into(), text.into());
    *inlines = if let [line] = lines.as_slice() {
        line.to_vec()
    } else {
        let mut boxed = vec![raw("\\vtop{")];
        for line in lines {
            boxed.push(raw("\\hbox{\\strut "));
            boxed.extend_from_slice(line);
            boxed.push(raw("}"));
        }
        boxed.push(raw("}"));
        boxed
    };
}

fn without_notes(rows: &[Row]) -> Vec<Row> {
    let mut rows = rows.to_vec();
    for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
        for block in &mut cell.blocks {
            if let Block::Plain(inlines) | Block::Para(inlines) = block {
                blank_notes(inlines);
            }
        }
    }
    rows
}

fn blank_notes(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::Note(_) => {
                *inline = Inline::Span(folio_core::model::Attr::empty(), Vec::new());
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
            | Inline::Link(_, children, _)
            | Inline::Cite(_, children) => blank_notes(children),
            _ => {}
        }
    }
}
