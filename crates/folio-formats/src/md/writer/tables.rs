//! Tables in the richest syntax a dialect offers for their contents.
use super::blocks::is_empty_attr;
use super::{Renderer, Variant, escape, html};
use crate::layout::grid::{GridOptions, grid_table};
use crate::layout::{Doc, Justify, blankline, blocks as shape, cat, cr, fill, nest, rect, text};
use crate::registry::FormatError;
use crate::writer::WrapMode;
use folio_core::model::{Alignment, Block, Cell, Row, Table};

fn justify(alignment: Alignment) -> Justify {
    match alignment {
        Alignment::Default | Alignment::Left => Justify::Left,
        Alignment::Right => Justify::Right,
        Alignment::Center => Justify::Center,
    }
}

fn has_spans(table: &Table) -> bool {
    shape::all_rows(table)
        .flat_map(|row| &row.cells)
        .any(|cell| cell.row_span > 1 || cell.column_span > 1)
}

impl Renderer<'_> {
    pub(super) fn table(&mut self, table: &Table) -> Result<Doc, FormatError> {
        let outer = std::mem::replace(&mut self.in_list, false);
        let result = self.table_with_caption(table);
        self.in_list = outer;
        result
    }

    fn table_with_caption(&mut self, table: &Table) -> Result<Doc, FormatError> {
        let caption_inlines: Vec<_> = table
            .caption
            .long
            .iter()
            .flat_map(|block| match block {
                Block::Plain(inlines) | Block::Para(inlines) => inlines.as_slice(),
                _ => &[],
            })
            .cloned()
            .collect();
        let notes = self.notes.len();
        let mut caption = self.inlines(&caption_inlines)?;
        if !is_empty_attr(&table.attr) && !caption.is_empty() {
            caption.push(cat![" ", escape::attributes(&table.attr)]);
        }
        let caption = if caption.is_empty() {
            caption
        } else if self.on("table_captions") {
            cat![blankline(), ": ", caption, blankline()]
        } else {
            cat![blankline(), caption, blankline()]
        };
        let relative = table
            .columns
            .iter()
            .any(|column| column.width.is_some_and(|width| width > 0.0));
        let spans = has_spans(table);
        let simple = shape::has_simple_cells(table) && !spans;
        let headed = table
            .head
            .rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| !cell.blocks.is_empty()));
        let markua = self.variant == Variant::Markua;
        let plain = |renderer: &Self, extension: &str| !markua && renderer.on(extension);
        if simple
            && !relative
            && plain(self, "simple_tables")
            && table.head.rows.len() <= 1
            && table.foot.rows.is_empty()
        {
            let body = self.dashed_table(table, headed, false)?;
            return Ok(cat![nest(2, body), nest(2, caption), blankline()]);
        }
        if simple && !relative && (markua || self.on("pipe_tables")) {
            return Ok(cat![self.pipe_table(table, headed)?, caption, blankline()]);
        }
        let flat = !spans
            && table.head.rows.len() <= 1
            && table.foot.rows.is_empty()
            && shape::all_rows(table)
                .flat_map(|row| &row.cells)
                .all(|cell| matches!(cell.blocks.as_slice(), [] | [Block::Plain(_)]));
        if flat && shape::body_rows(table).next().is_some() && plain(self, "multiline_tables") {
            let body = self.dashed_table(table, headed, true)?;
            return Ok(cat![nest(2, body), nest(2, caption), blankline()]);
        }
        if plain(self, "grid_tables") && self.options.columns >= 8 * table.columns.len() {
            return Ok(cat![self.grid(table)?, caption, blankline()]);
        }
        if (simple || (markua && shape::has_simple_cells(table)))
            && (markua || self.on("pipe_tables"))
        {
            return Ok(cat![self.pipe_table(table, headed)?, caption, blankline()]);
        }
        if !markua && self.on("raw_html") {
            // The HTML table carries the caption and its notes itself.
            self.notes.truncate(notes);
            let block = Block::Table(Box::new(table.clone()));
            let html = html::block(&block, self.options, self.context)?;
            return Ok(cat![self.html_block(&html), blankline()]);
        }
        Ok(cat!["[TABLE]", caption, blankline()])
    }

    fn cell(&mut self, cell: &Cell) -> Result<Doc, FormatError> {
        Ok(self.blocks(&cell.blocks)?.chomp().nestle())
    }

    fn row(&mut self, row: &Row, columns: usize) -> Result<Vec<Doc>, FormatError> {
        let mut cells = Vec::with_capacity(columns);
        for cell in &row.cells {
            cells.push(self.cell(cell)?);
            for _ in 1..cell.column_span.clamp(1, columns as i64) {
                cells.push(Doc::default());
            }
        }
        cells.resize(columns, Doc::default());
        Ok(cells)
    }

    fn body(&mut self, table: &Table) -> Result<Vec<Vec<Doc>>, FormatError> {
        let columns = table.columns.len();
        table
            .head
            .rows
            .iter()
            .skip(1)
            .chain(shape::body_rows(table))
            .chain(&table.foot.rows)
            .map(|row| self.row(row, columns))
            .collect()
    }

    fn head(&mut self, table: &Table) -> Result<Vec<Doc>, FormatError> {
        let columns = table.columns.len();
        match table.head.rows.first() {
            Some(row) => self.row(row, columns),
            None => Ok(vec![Doc::default(); columns]),
        }
    }

    /// Simple and multiline tables: columns marked by dashes.
    fn dashed_table(
        &mut self,
        table: &Table,
        headed: bool,
        multiline: bool,
    ) -> Result<Doc, FormatError> {
        let head = self.head(table)?;
        let rows = self.body(table)?;
        let unwrapped = self.options.wrap == WrapMode::None;
        // Pandoc measures relative widths against one column less.
        let available = self.options.columns.saturating_sub(1);
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                let cells = || std::iter::once(&head).chain(&rows).map(|row| &row[column]);
                let full = cells().map(Doc::offset).max().unwrap_or(0) + 2;
                if !multiline {
                    return full;
                }
                let least = cells().map(Doc::min_offset).max().unwrap_or(0) + 2;
                let share = table.columns[column].width.unwrap_or(0.0).clamp(0.0, 1e4);
                let share = (share * available as f64).floor() as usize;
                if unwrapped {
                    full.max(share)
                } else {
                    least.max(share)
                }
            })
            .collect();
        let line = |cells: &[Doc]| {
            let mut line = Doc::default();
            for (index, cell) in cells.iter().enumerate() {
                if index > 0 {
                    line.push(fill(" "));
                }
                line.push(rect(
                    justify(table.columns[index].alignment),
                    widths[index],
                    cell,
                ));
            }
            cat![line, cr()]
        };
        let dashes = widths
            .iter()
            .map(|width| "-".repeat(*width))
            .collect::<Vec<_>>()
            .join(" ");
        let total = widths.iter().sum::<usize>() + widths.len().saturating_sub(1);
        let border = if multiline && headed {
            "-".repeat(total)
        } else {
            dashes.clone()
        };
        let mut out = Doc::default();
        if headed {
            if multiline {
                out.push(cat![border.as_str(), cr()]);
            }
            out.push(line(&head));
        }
        out.push(cat![dashes, cr()]);
        for (index, row) in rows.iter().enumerate() {
            if multiline && index > 0 {
                out.push(blankline());
            }
            out.push(line(row));
        }
        // A single multiline row needs the blank line to be told apart.
        if multiline && rows.len() < 2 {
            out.push(blankline());
        }
        if multiline || !headed {
            out.push(border);
            out.push(cr());
        }
        Ok(out)
    }

    fn pipe_table(&mut self, table: &Table, headed: bool) -> Result<Doc, FormatError> {
        let mut head = self.head(table)?;
        if !headed {
            head = vec![Doc::default(); table.columns.len()];
        }
        let escape_bars = |cells: Vec<Doc>| -> Vec<String> {
            cells
                .into_iter()
                .map(|cell| cell.render(None).replace('\n', " "))
                .collect()
        };
        let head = escape_bars(head);
        let rows: Vec<Vec<String>> = self.body(table)?.into_iter().map(escape_bars).collect();
        let mut widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                std::iter::once(&head)
                    .chain(&rows)
                    .map(|row| crate::layout::width(&row[column]))
                    .max()
                    .unwrap_or(0)
                    .max(3)
            })
            .collect();
        let total: usize = widths.iter().sum();
        let aligned = total <= self.options.columns;
        if !aligned {
            widths = table
                .columns
                .iter()
                .map(|column| match column.width {
                    Some(share) if self.variant == Variant::Markdown => {
                        ((share.clamp(0.0, 1.0) * self.options.columns as f64) as usize)
                            .saturating_sub(2)
                            .max(2)
                    }
                    _ => 2,
                })
                .collect();
        }
        let line = |cells: &[String]| {
            let mut line = String::from("|");
            for (index, cell) in cells.iter().enumerate() {
                let missing = if aligned {
                    widths[index].saturating_sub(crate::layout::width(cell))
                } else {
                    0
                };
                let before = match table.columns[index].alignment {
                    Alignment::Right => missing,
                    Alignment::Center => missing / 2,
                    Alignment::Default | Alignment::Left => 0,
                };
                line.push(' ');
                line.push_str(&" ".repeat(before));
                line.push_str(cell);
                line.push_str(&" ".repeat(missing - before));
                line.push_str(" |");
            }
            cat![line, cr()]
        };
        let mut rule = String::from("|");
        for (column, width) in table.columns.iter().zip(&widths) {
            rule.push_str(&match column.alignment {
                Alignment::Default => "-".repeat(width + 2),
                Alignment::Left => format!(":{}", "-".repeat(width + 1)),
                Alignment::Right => format!("{}:", "-".repeat(width + 1)),
                Alignment::Center => format!(":{}:", "-".repeat(*width)),
            });
            rule.push('|');
        }
        let mut out = cat![line(&head), rule, cr()];
        for row in &rows {
            out.push(line(row));
        }
        Ok(out)
    }

    fn grid(&mut self, table: &Table) -> Result<Doc, FormatError> {
        let options = GridOptions {
            columns: self.options.columns,
            unwrapped: self.options.wrap == WrapMode::None,
            alignment_marks: true,
        };
        let mut failure = None;
        let doc = grid_table(table, &options, &mut |blocks| {
            self.blocks(blocks).unwrap_or_else(|error| {
                failure.get_or_insert(error);
                Doc::default()
            })
        });
        failure.map_or(Ok(cat![doc, cr()]), Err)
    }
}
