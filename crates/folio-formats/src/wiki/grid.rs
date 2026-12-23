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
}

impl SectionGrid {
    pub(crate) fn new(columns: usize, rows: usize) -> Self {
        Self {
            covered: vec![0; columns],
            rows_left: rows,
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
            let free = self.covered[column..]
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
pub(crate) fn unspanned_rows<'a>(
    rows: impl ExactSizeIterator<Item = &'a Row>,
    columns: usize,
) -> impl Iterator<Item = Vec<Option<&'a Cell>>> {
    let mut grid = SectionGrid::new(columns, rows.len());
    rows.map(move |row| {
        let mut cells = vec![None; columns];
        for placed in grid.place(row) {
            cells[placed.column] = placed.cell;
        }
        cells
    })
}

/// Every row below the table head, without spans.
pub(crate) fn unspanned_body<'a>(table: &'a Table) -> impl Iterator<Item = Vec<Option<&'a Cell>>> {
    let columns = table.columns.len();
    table
        .bodies
        .iter()
        .flat_map(|body| [&body.intermediate_head, &body.body_rows])
        .chain([&table.foot.rows])
        .flat_map(move |rows| unspanned_rows(rows.iter(), columns))
}

pub(crate) fn column_alignment(table: &Table, column: usize) -> Alignment {
    table
        .columns
        .get(column)
        .map_or(Alignment::Default, |column| column.alignment)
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
        let mut grid = SectionGrid::new(3, rows.len());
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
}
