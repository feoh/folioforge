//! Table geometry: where each cell of a row lands once spans are applied.

use folio_core::model::{Alignment, Cell, Row, Table};

/// A cell with its column and its spans clipped to the table. `cell` is `None`
/// for a position the source row left out.
#[derive(Clone, Copy)]
pub(crate) struct PlacedCell<'a> {
    pub(crate) column: usize,
    pub(crate) row_span: usize,
    pub(crate) column_span: usize,
    pub(crate) cell: Option<&'a Cell>,
}

/// Places the rows of one table section. Spans do not leave the section.
pub(crate) struct SectionGrid {
    /// Rows each column is still covered by a cell from an earlier row.
    covered: Vec<usize>,
    rows_left: usize,
    /// No cell reaches from a row header column into the columns after it.
    head_columns: usize,
}

impl SectionGrid {
    pub(crate) fn new(columns: usize, rows: usize, head_columns: usize) -> Self {
        Self {
            covered: vec![0; columns],
            rows_left: rows,
            head_columns,
        }
    }

    pub(crate) fn place<'a>(&mut self, row: &'a Row) -> Vec<PlacedCell<'a>> {
        let columns = self.covered.len();
        let mut cells = row.cells.iter();
        let mut placed = Vec::new();
        let mut column = 0;
        while column < columns {
            if self.covered[column] > 0 {
                self.covered[column] -= 1;
                column += 1;
                continue;
            }
            let cell = cells.next();
            let span = |value: i64| usize::try_from(value.max(1)).unwrap_or(usize::MAX);
            let row_span = cell
                .map_or(1, |cell| span(cell.row_span))
                .min(self.rows_left.max(1));
            let wanted = cell.map_or(1, |cell| span(cell.column_span));
            let boundary = if column < self.head_columns {
                self.head_columns.min(columns)
            } else {
                columns
            };
            let free = self.covered[column..boundary]
                .iter()
                .take(wanted)
                .take_while(|covered| **covered == 0)
                .count();
            self.covered[column..column + free].fill(row_span - 1);
            placed.push(PlacedCell {
                column,
                row_span,
                column_span: free,
                cell,
            });
            column += free;
        }
        self.rows_left = self.rows_left.saturating_sub(1);
        placed
    }
}

/// Rows without spans: a spanning cell keeps its first position and the other
/// positions it covers are `None`.
fn unspanned_rows<'a>(
    rows: impl ExactSizeIterator<Item = &'a Row>,
    columns: usize,
    head_columns: usize,
) -> impl Iterator<Item = Vec<Option<&'a Cell>>> {
    let mut grid = SectionGrid::new(columns, rows.len(), head_columns);
    rows.map(move |row| {
        let mut cells = vec![None; columns];
        for placed in grid.place(row) {
            cells[placed.column] = placed.cell;
        }
        cells
    })
}

/// Every row below the table head, without spans.
pub(crate) fn unspanned_body(table: &Table) -> impl Iterator<Item = Vec<Option<&Cell>>> {
    let columns = table.columns.len();
    table
        .bodies
        .iter()
        .flat_map(|body| {
            let head_columns = usize::try_from(body.row_head_columns).unwrap_or(0);
            [
                (&body.intermediate_head, 0),
                (&body.body_rows, head_columns),
            ]
        })
        .chain([(&table.foot.rows, 0)])
        .flat_map(move |(rows, head_columns)| unspanned_rows(rows.iter(), columns, head_columns))
}

pub(crate) fn column_alignment(table: &Table, column: usize) -> Alignment {
    table
        .columns
        .get(column)
        .map_or(Alignment::Default, |column| column.alignment)
}

/// The rows of the table head, without spans.
pub(crate) fn unspanned_head(table: &Table) -> impl Iterator<Item = Vec<Option<&Cell>>> {
    unspanned_rows(table.head.rows.iter(), table.columns.len(), 0)
}

/// Whether the table has a header line: a first head row with any content in
/// the columns of the table.
pub(crate) fn has_head(table: &Table) -> bool {
    unspanned_head(table)
        .next()
        .is_some_and(|row| row.iter().flatten().any(|cell| !cell.blocks.is_empty()))
}

/// Pad every cell to its column's width so that the padding shows the column
/// alignment: at least two spaces on each free side, except in the first
/// `tight_rows` rows. Returns the column widths.
pub(crate) fn pad_columns(
    table: &Table,
    rows: &mut [Vec<String>],
    tight_rows: usize,
) -> Vec<usize> {
    let mut widths = vec![0; table.columns.len()];
    for (column, width) in widths.iter_mut().enumerate() {
        let alignment = column_alignment(table, column);
        let margin = match alignment {
            Alignment::Default => 0,
            Alignment::Left | Alignment::Right => 2,
            Alignment::Center => 4,
        };
        *width = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let margin = if index < tight_rows { 0 } else { margin };
                row[column].chars().count() + margin
            })
            .max()
            .unwrap_or(0);
        for row in rows.iter_mut() {
            let cell = &mut row[column];
            let missing = *width - cell.chars().count();
            let before = match alignment {
                Alignment::Default | Alignment::Left => 0,
                Alignment::Right => missing,
                Alignment::Center => missing / 2,
            };
            *cell = format!(
                "{}{cell}{}",
                " ".repeat(before),
                " ".repeat(missing - before)
            );
        }
    }
    widths
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::model::Attr;

    fn row(spans: &[(i64, i64)]) -> Row {
        Row {
            attr: Attr::empty(),
            cells: spans
                .iter()
                .map(|(row_span, column_span)| Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: *row_span,
                    column_span: *column_span,
                    blocks: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn spans_are_clipped_to_the_section_and_short_rows_are_filled() {
        let rows = [row(&[(1, 1), (9, 1)]), row(&[(1, 9), (1, 1)]), row(&[])];
        let mut grid = SectionGrid::new(3, rows.len(), 0);
        let shape = |cells: Vec<PlacedCell<'_>>| {
            cells
                .iter()
                .map(|cell| {
                    (
                        cell.column,
                        cell.row_span,
                        cell.column_span,
                        cell.cell.is_some(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shape(grid.place(&rows[0])),
            [(0, 1, 1, true), (1, 3, 1, true), (2, 1, 1, false)]
        );
        assert_eq!(
            shape(grid.place(&rows[1])),
            [(0, 1, 1, true), (2, 1, 1, true)]
        );
        assert_eq!(
            shape(grid.place(&rows[2])),
            [(0, 1, 1, false), (2, 1, 1, false)]
        );
    }

    #[test]
    fn row_headers_do_not_reach_into_the_body() {
        let row = row(&[(1, 2), (1, 2)]);
        let mut grid = SectionGrid::new(3, 1, 1);
        let spans: Vec<_> = grid
            .place(&row)
            .iter()
            .map(|cell| (cell.column, cell.column_span))
            .collect();
        assert_eq!(spans, [(0, 1), (1, 2)]);
    }
}
