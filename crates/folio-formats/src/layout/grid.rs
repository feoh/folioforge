//! Bordered text tables with column and row spans.

use crate::layout::{Doc, Justify, Node, cat, cr, fill, rect, text};
use folio_core::model::{Alignment, Block, Row, Table};

/// Limit on the width a document can give a column, in lines.
const MAX_SHARE: f64 = 8.0;

pub struct GridOptions {
    pub columns: usize,
    /// Keep every cell on as few lines as its contents allow.
    pub unwrapped: bool,
    /// Mark column alignment with colons in the header rule.
    pub alignment_marks: bool,
}

/// One slot of the table lattice.
#[derive(Clone, Default)]
struct Slot {
    /// The cell drawn here; later slots of a span share its number.
    cell: Option<usize>,
    /// First row of the cell.
    row: usize,
}

struct Rendered {
    contents: Doc,
    column: usize,
    span: usize,
}

struct Lattice {
    cells: Vec<Rendered>,
    rows: Vec<Vec<Slot>>,
}

/// Rules drawn between rows: heads and feet are set off by a double rule.
fn rule_marks(head: usize, body: usize, foot: usize) -> Vec<char> {
    let rows = head + body + foot;
    let mut marks = vec!['-'; rows + 1];
    if head > 0 {
        marks[head] = '=';
    }
    if foot > 0 {
        marks[head + body] = '=';
        marks[rows] = '=';
    }
    marks
}

pub fn grid_table(
    table: &Table,
    options: &GridOptions,
    render: &mut impl FnMut(&[Block]) -> Doc,
) -> Doc {
    ruled_table(table, options, false, render)
}

/// A grid table for dialects without header rules: the rule above the table
/// carries the alignment and the head is set off like any other row.
pub fn grid_table_ruled_above(
    table: &Table,
    options: &GridOptions,
    render: &mut impl FnMut(&[Block]) -> Doc,
) -> Doc {
    ruled_table(table, options, true, render)
}

fn ruled_table(
    table: &Table,
    options: &GridOptions,
    ruled_above: bool,
    render: &mut impl FnMut(&[Block]) -> Doc,
) -> Doc {
    let count = table.columns.len();
    if count == 0 {
        return Doc::default();
    }
    let mut lattice = Lattice {
        cells: Vec::new(),
        rows: Vec::new(),
    };
    let head: Vec<&Row> = table.head.rows.iter().collect();
    lattice.add_section(&head, count, render);
    let mut body = 0;
    for part in &table.bodies {
        let rows: Vec<&Row> = part
            .intermediate_head
            .iter()
            .chain(&part.body_rows)
            .collect();
        body += rows.len();
        lattice.add_section(&rows, count, render);
    }
    let foot: Vec<&Row> = table.foot.rows.iter().collect();
    lattice.add_section(&foot, count, render);
    if lattice.rows.is_empty() {
        return Doc::default();
    }

    let widths = lattice.widths(table, options);
    let (head, body) = if ruled_above {
        (0, head.len() + body)
    } else {
        (head.len(), body)
    };
    let marks = rule_marks(head, body, foot.len());
    let mut whole = Doc::default();
    for (row, &mark) in marks.iter().enumerate() {
        let column_rule = row == head;
        let aligned = (column_rule && options.alignment_marks).then_some(table);
        whole.push(lattice.rule(row, mark, &widths, column_rule, aligned));
        whole.push(cr());
        if row < lattice.rows.len() {
            whole.push(lattice.contents(row, &widths));
            whole.push(cr());
        }
    }
    whole.chomp()
}

impl Lattice {
    /// Place the rows of a head, body or foot; spans end with the section.
    fn add_section(
        &mut self,
        rows: &[&Row],
        count: usize,
        render: &mut impl FnMut(&[Block]) -> Doc,
    ) {
        let first = self.rows.len();
        self.rows
            .extend((0..rows.len()).map(|_| vec![Slot::default(); count]));
        for (offset, row) in rows.iter().enumerate() {
            let top = first + offset;
            let mut column = 0;
            for cell in &row.cells {
                while column < count && self.rows[top][column].cell.is_some() {
                    column += 1;
                }
                if column == count {
                    break;
                }
                let wanted = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                let span = self.rows[top][column..]
                    .iter()
                    .take(wanted)
                    .take_while(|slot| slot.cell.is_none())
                    .count();
                let height = usize::try_from(cell.row_span)
                    .unwrap_or(1)
                    .clamp(1, rows.len() - offset);
                let number = self.cells.len();
                self.cells.push(Rendered {
                    contents: render(&cell.blocks),
                    column,
                    span,
                });
                for slots in &mut self.rows[top..top + height] {
                    slots[column..column + span].fill(Slot {
                        cell: Some(number),
                        row: top,
                    });
                }
                column += span;
            }
            for column in 0..count {
                if self.rows[top][column].cell.is_none() {
                    let number = self.cells.len();
                    self.cells.push(Rendered {
                        contents: Doc::default(),
                        column,
                        span: 1,
                    });
                    self.rows[top][column] = Slot {
                        cell: Some(number),
                        row: top,
                    };
                }
            }
        }
    }

    fn widths(&self, table: &Table, options: &GridOptions) -> Vec<usize> {
        let count = table.columns.len();
        let official = |share: f64| {
            ((share.clamp(0.0, MAX_SHARE) * options.columns as f64) as usize).saturating_sub(3)
        };
        let mut minimum = vec![1; count];
        let mut full = vec![1; count];
        for cell in &self.cells {
            let mut widest = cell.contents.offset();
            let mut least_doc = cell.contents.clone().chomp_breaks();
            for node in least_doc.nodes_mut().iter_mut().rev() {
                if *node == Node::Space {
                    *node = Node::Text(" ".into());
                } else {
                    break;
                }
            }
            let mut least = if options.unwrapped {
                widest
            } else {
                least_doc.min_offset()
            };
            let columns = cell.column..cell.column + cell.span;
            if cell.span > 1 {
                let share = table.columns[columns.clone()]
                    .iter()
                    .filter_map(|column| column.width)
                    .sum();
                least = least.max(official(share));
                widest = widest / cell.span + widest % cell.span;
                least = least / cell.span + least % cell.span;
            }
            for column in columns {
                full[column] = full[column].max(widest);
                minimum[column] = minimum[column].max(least);
            }
        }
        // A proportional width smaller than one printable cell stays flexible.
        let mut widths: Vec<Option<usize>> = table
            .columns
            .iter()
            .map(|column| {
                column
                    .width
                    .filter(|width| *width > 0.0)
                    .map(official)
                    .filter(|width| *width > 0)
            })
            .collect();
        let mut available = options
            .columns
            .saturating_sub(3 * count + 1)
            .saturating_sub(widths.iter().flatten().sum());
        // Narrow columns keep their width; the wide ones share what is left.
        loop {
            let open = widths.iter().filter(|width| width.is_none()).count();
            if open == 0 {
                break;
            }
            let even = available / open;
            let mut settled = false;
            for (width, full) in widths.iter_mut().zip(&full) {
                if width.is_none() && *full <= even {
                    *width = Some(*full);
                    available -= full;
                    settled = true;
                }
            }
            if !settled {
                for width in &mut widths {
                    width.get_or_insert(even);
                }
            }
        }
        widths
            .into_iter()
            .zip(minimum)
            .map(|(width, minimum)| width.unwrap_or(0).max(minimum))
            .collect()
    }

    fn cell_at(&self, row: usize, column: usize) -> Option<usize> {
        self.rows.get(row).and_then(|slots| slots[column].cell)
    }

    fn contents(&self, row: usize, widths: &[usize]) -> Doc {
        let mut line = cat![fill("| ")];
        let mut column = 0;
        while column < widths.len() {
            let slot = &self.rows[row][column];
            let cell = &self.cells[slot.cell.unwrap_or_default()];
            let span = cell.span;
            let size = widths[column..column + span].iter().sum::<usize>() + 3 * (span - 1);
            let empty = Doc::default();
            let contents = if slot.row == row {
                &cell.contents
            } else {
                &empty
            };
            line.push(rect(Justify::Left, size, contents));
            column += span;
            line.push(fill(if column < widths.len() { " | " } else { " |" }));
        }
        line
    }

    /// The rule above `row`, or below the last one. A `column_rule` shows
    /// every column that some row uses, even where a cell spans several.
    fn rule(
        &self,
        row: usize,
        mark: char,
        widths: &[usize],
        column_rule: bool,
        aligned: Option<&Table>,
    ) -> Doc {
        let mut line = String::new();
        let closes_right = |alignment| matches!(alignment, Alignment::Right | Alignment::Center);
        // A spanning cell shows its alignment at both of its ends.
        let mut marks_right = vec![false; widths.len()];
        if let Some(table) = aligned {
            for (mark, column) in marks_right.iter_mut().zip(&table.columns) {
                *mark = closes_right(column.alignment);
            }
            for cell in self.cells.iter().filter(|cell| cell.span > 1) {
                marks_right[cell.column + cell.span - 1] |=
                    closes_right(table.columns[cell.column].alignment);
            }
        }
        let open = |column: usize| {
            row > 0
                && row < self.rows.len()
                && self.cell_at(row - 1, column) == self.cell_at(row, column)
        };
        let joined = |row: usize, column: usize| {
            column > 0
                && column < widths.len()
                && self.cell_at(row, column - 1) == self.cell_at(row, column)
        };
        for (column, size) in widths.iter().enumerate() {
            let inside = if column_rule {
                (0..self.rows.len()).all(|row| joined(row, column))
            } else {
                (row == 0 || joined(row - 1, column))
                    && (row == self.rows.len() || joined(row, column))
            };
            let closed_left = column > 0 && !open(column - 1);
            line.push(if inside && column > 0 {
                if open(column) { ' ' } else { mark }
            } else if open(column) && !closed_left {
                '|'
            } else {
                '+'
            });
            if open(column) {
                line.push_str(&" ".repeat(size + 2));
                continue;
            }
            let alignment = aligned.map(|table| table.columns[column].alignment);
            let left = matches!(alignment, Some(Alignment::Left | Alignment::Center));
            let right = marks_right[column];
            line.push(if left { ':' } else { mark });
            line.extend(std::iter::repeat_n(mark, *size));
            line.push(if right { ':' } else { mark });
        }
        line.push(if open(widths.len() - 1) { '|' } else { '+' });
        text(&line)
    }
}
