//! `longtable` output.

use super::engine::{Engine, Feature, braces};
use super::escape::label;
use crate::registry::CaptionPosition;
use crate::tex_layout::{Doc, join, stack};
use crate::xml_doc::grid_rows;
use folio_core::model::{Alignment, Block, Cell, Inline, Row, Table};

struct Column {
    alignment: Alignment,
    width: f64,
}

struct Columns {
    specs: Vec<Column>,
    /// How many columns the table itself has.
    declared: usize,
    /// Columns are sized by their content rather than to a given width.
    natural: bool,
    /// Whether cells are set as paragraphs of a fixed width.
    paragraphs: bool,
}

impl Engine<'_> {
    pub(super) fn table(&mut self, table: &Table) -> Doc {
        self.features.insert(Feature::Tables);
        let columns = columns_of(table);
        let (short, caption) = self.caption(&table.caption);
        let has_caption = !caption.is_empty() || !table.attr.identifier.is_empty();
        // Pandoc drops table header rows that have no declared columns.
        let head = if columns.declared == 0 {
            Doc::empty()
        } else {
            self.rows(&table.head.rows, &columns, true)
        };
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
        let grid = match grid_rows(rows, columns.declared) {
            Ok(grid) => grid,
            Err(message) => {
                self.fail(message);
                return result;
            }
        };
        for (_, placed_cells) in grid {
            let mut cells = Vec::new();
            let mut position = 0;
            for placed in placed_cells {
                // A column that a cell from above covers is an empty slot.
                while position < placed.column {
                    cells.push(Doc::empty());
                    position += 1;
                }
                cells.push(match placed.cell {
                    Some(cell) => {
                        let spans = (placed.column_span, placed.row_span);
                        self.cell(cell, position, spans, columns, is_head)
                    }
                    None => Doc::empty(),
                });
                position += placed.column_span;
            }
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
        (span, row_span): (usize, usize),
        columns: &Columns,
        is_head: bool,
    ) -> Doc {
        let column = columns.specs.get(position);
        let own_alignment = match cell.alignment {
            Alignment::Default => column.map_or(Alignment::Default, |column| column.alignment),
            alignment => alignment,
        };
        let has_breaks = cell.blocks.iter().any(has_line_break);
        let needs_minipage = !columns.natural
            && !cell.blocks.is_empty()
            && (is_head
                || has_breaks
                || cell
                    .blocks
                    .iter()
                    .any(|block| !matches!(block, Block::Plain(_) | Block::Para(_))));
        let mut content = if columns.natural && has_breaks {
            self.boxed_lines(&cell.blocks)
        } else if needs_minipage {
            self.minipage(|engine| engine.blocks(&cell.blocks))
        } else {
            self.blocks(&cell.blocks)
        };
        if needs_minipage {
            let mut body = content.chomp();
            if has_breaks {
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
            let width = if columns.paragraphs { "=" } else { "*" };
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
                    .map(|column| column.width)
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

    /// Lines of a cell that has no width to break them in.
    fn boxed_lines(&mut self, blocks: &[Block]) -> Doc {
        let mut result = Doc::empty();
        for block in blocks {
            let rendered = match block {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    let mut lines = Vec::new();
                    for line in inlines.split(|inline| *inline == Inline::LineBreak) {
                        lines.push(self.inlines(line).inside("\\hbox{\\strut ", "}"));
                    }
                    join(lines, &Doc::empty()).inside("\\vtop{", "}")
                }
                other => self.block(other),
            };
            result = result.above_blank(rendered);
        }
        result
    }
}

fn columns_of(table: &Table) -> Columns {
    let natural = table.columns.iter().all(|column| column.width.is_none());
    let simple = natural
        && section_is_simple(&table.head.rows, table.columns.len())
        && table.bodies.iter().all(|body| {
            section_is_simple(&body.intermediate_head, table.columns.len())
                && section_is_simple(&body.body_rows, table.columns.len())
        })
        && section_is_simple(&table.foot.rows, table.columns.len());
    let even = 1.0 / table.columns.len().max(1) as f64;
    let mut specs = table
        .columns
        .iter()
        .map(|column| Column {
            alignment: column.alignment,
            width: if natural {
                even
            } else {
                column
                    .width
                    .filter(|width| width.is_finite())
                    .unwrap_or(0.0)
            },
        })
        .collect::<Vec<_>>();
    // A table without columns still has the one that LaTeX needs.
    if specs.is_empty() {
        specs.push(Column {
            alignment: Alignment::Left,
            width: even,
        });
    }
    Columns {
        specs,
        declared: table.columns.len(),
        natural,
        paragraphs: !simple,
    }
}

fn section_is_simple(rows: &[Row], columns: usize) -> bool {
    grid_rows(rows, columns).is_ok_and(|grid| {
        grid.into_iter().flat_map(|(_, cells)| cells).all(|placed| {
            placed.cell.map_or(true, |cell| {
                matches!(
                    cell.blocks.as_slice(),
                    [] | [Block::Plain(_) | Block::Para(_)]
                ) && !cell.blocks.iter().any(has_line_break)
            })
        })
    })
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

fn has_line_break(block: &Block) -> bool {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => inlines.contains(&Inline::LineBreak),
        _ => false,
    }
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
