//! Tables, laid out on their column grid.

use super::attributes::{attributes, borrow_pairs, identifier_and_classes, key_values};
use super::markup::Markup;
use super::render::{Renderer, attribute};
use folio_core::model::{Alignment, Attr, Cell, ColumnSpec, Row, Table, TableBody};

/// A cell after its spans are cut to the space that is free on the grid.
pub(super) struct PlacedCell<'a> {
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
    /// `None` for a position no cell of the row covers.
    pub cell: Option<&'a Cell>,
}

/// Place the rows of one table section on `columns` columns. Cells do not
/// cross from the leading `head_columns` into the rest.
pub(super) fn place_rows(
    rows: &[Row],
    columns: usize,
    head_columns: usize,
) -> Vec<Vec<PlacedCell<'_>>> {
    let mut covered = vec![0_usize; columns];
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let mut placed = Vec::new();
            let mut cells = row.cells.iter();
            let mut column = 0;
            while column < columns {
                if covered[column] > 0 {
                    covered[column] -= 1;
                    column += 1;
                    continue;
                }
                let cell = cells.next();
                let limit = if column < head_columns {
                    head_columns.min(columns)
                } else {
                    columns
                };
                let span = |value: i64| usize::try_from(value).unwrap_or(1).max(1);
                let column_span = covered[column..limit]
                    .iter()
                    .take(cell.map_or(1, |cell| span(cell.column_span)))
                    .take_while(|rows| **rows == 0)
                    .count();
                let row_span = cell
                    .map_or(1, |cell| span(cell.row_span))
                    .min(rows.len() - index);
                covered[column..column + column_span].fill(row_span - 1);
                placed.push(PlacedCell {
                    column,
                    row_span,
                    column_span,
                    cell,
                });
                column += column_span;
            }
            placed
        })
        .collect()
}

/// A share of the line width in whole percent, rounded down.
fn percent(width: f64) -> u64 {
    (width * 100.0) as u64
}

impl Renderer<'_> {
    pub(super) fn table(&mut self, table: &Table, out: &mut Markup) {
        let mut table_attributes = identifier_and_classes(&table.attr, self.naming());
        let widths = table
            .columns
            .iter()
            .filter_map(|column| column.width)
            .collect::<Vec<_>>();
        let total = widths.iter().sum::<f64>();
        let style = (total > 0.0 && total < 1.0)
            .then(|| format!("width:{}%;", percent(total)))
            .filter(|_| attribute(&table.attr, "style").is_none());
        table_attributes.extend(key_values(
            style
                .as_deref()
                .map(|style| ("style", style))
                .into_iter()
                .chain(borrow_pairs(&table.attr)),
            self.html5,
        ));
        out.open("table", &table_attributes);
        out.newline();
        if !table.caption.long.is_empty() {
            out.open("caption", &[]);
            self.blocks(&table.caption.long, out);
            out.close("caption");
            out.newline();
        }
        if !widths.is_empty() {
            self.column_group(&table.columns, out);
        }
        // Without columns, even populated header rows have no renderable cells.
        if !table.columns.is_empty() && table.head.rows.iter().any(has_content) {
            out.open("thead", &attributes(&table.head.attr, self.naming()));
            out.newline();
            self.rows(&table.head.rows, &table.columns, HeadCells::All, out);
            out.close("thead");
            out.newline();
        }
        for (index, body) in table.bodies.iter().enumerate() {
            if index > 0 {
                out.newline();
            }
            self.table_body(body, &table.columns, out);
        }
        if table.foot.rows.iter().any(|row| !row.cells.is_empty()) {
            out.open("tfoot", &attributes(&table.foot.attr, self.naming()));
            out.newline();
            self.rows(&table.foot.rows, &table.columns, HeadCells::Leading(0), out);
            out.close("tfoot");
            out.newline();
        }
        out.newline();
        out.close("table");
    }

    fn column_group(&mut self, columns: &[ColumnSpec], out: &mut Markup) {
        out.open("colgroup", &[]);
        out.newline();
        for column in columns {
            let width = column.width.map(|width| {
                let width = percent(width);
                if self.html5 {
                    ("style".to_owned(), format!("width: {width}%"))
                } else {
                    ("width".to_owned(), format!("{width}%"))
                }
            });
            out.void("col", width.as_slice());
            out.newline();
        }
        out.close("colgroup");
        out.newline();
    }

    fn table_body(&mut self, body: &TableBody, columns: &[ColumnSpec], out: &mut Markup) {
        out.open("tbody", &attributes(&body.attr, self.naming()));
        out.newline();
        if !body.intermediate_head.is_empty() {
            self.rows(&body.intermediate_head, columns, HeadCells::All, out);
            out.newline();
        }
        let head_columns = usize::try_from(body.row_head_columns).unwrap_or(0);
        self.rows(
            &body.body_rows,
            columns,
            HeadCells::Leading(head_columns),
            out,
        );
        out.close("tbody");
    }

    fn rows(&mut self, rows: &[Row], columns: &[ColumnSpec], head: HeadCells, out: &mut Markup) {
        let head_columns = match head {
            HeadCells::All => 0,
            HeadCells::Leading(columns) => columns,
        };
        for (row, cells) in rows
            .iter()
            .zip(place_rows(rows, columns.len(), head_columns))
        {
            out.open("tr", &attributes(&row.attr, self.naming()));
            out.newline();
            for cell in cells {
                let is_head = match head {
                    HeadCells::All => true,
                    HeadCells::Leading(columns) => cell.column < columns,
                };
                self.cell(&cell, columns, if is_head { "th" } else { "td" }, out);
                out.newline();
            }
            out.close("tr");
            out.newline();
        }
    }

    fn cell(
        &mut self,
        placed: &PlacedCell<'_>,
        columns: &[ColumnSpec],
        tag: &str,
        out: &mut Markup,
    ) {
        let alignment = placed
            .cell
            .map(|cell| cell.alignment)
            .filter(|alignment| *alignment != Alignment::Default)
            .or_else(|| columns.get(placed.column).map(|column| column.alignment));
        let align = match alignment {
            Some(Alignment::Left) => Some("left"),
            Some(Alignment::Right) => Some("right"),
            Some(Alignment::Center) => Some("center"),
            Some(Alignment::Default) | None => None,
        };
        let mut attributes = Vec::new();
        for (name, span) in [
            ("colspan", placed.column_span),
            ("rowspan", placed.row_span),
        ] {
            if span > 1 {
                attributes.push((name.to_owned(), span.to_string()));
            }
        }
        let empty = folio_core::model::Attr::empty();
        attributes.extend(self.cell_style(placed.cell.map_or(&empty, |cell| &cell.attr), align));
        out.open(tag, &attributes);
        if let Some(cell) = placed.cell {
            self.blocks(&cell.blocks, out);
        }
        out.close(tag);
    }
}

#[derive(Clone, Copy)]
enum HeadCells {
    All,
    Leading(usize),
}

/// Whether a head row has cells other than bare empty ones.
fn has_content(row: &Row) -> bool {
    let is_bare = |attr: &Attr| *attr == Attr::empty();
    row.cells
        .iter()
        .any(|cell| !(is_bare(&row.attr) && is_bare(&cell.attr) && cell.blocks.is_empty()))
}
