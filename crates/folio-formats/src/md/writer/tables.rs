//! Tables in the richest syntax a dialect offers for their contents.
use super::blocks::is_empty_attr;
use super::{Renderer, Variant, escape, html};
use crate::layout::grid::{GridOptions, grid_table};
use crate::layout::{
    Doc, Justify, Node, blankline, blocks as shape, cat, cr, fill, nest, rect, space, text,
};
use crate::registry::FormatError;
use crate::writer::WrapMode;
use folio_core::model::{Alignment, Block, Cell, Inline, Table};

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

fn has_simple_visible_cells(table: &Table) -> bool {
    let columns = table.columns.len();
    for section in shape::row_sections(table) {
        let mut covered = vec![0i64; columns];
        for row in section {
            let mut column = 0;
            let mut covering = Vec::new();
            // Ignore cells covered by an earlier span, matching the row renderer.
            for cell in &row.cells {
                while column < columns && covered[column] > 0 {
                    column += 1;
                }
                if column == columns {
                    break;
                }
                let simple = match cell.blocks.as_slice() {
                    [] => true,
                    [Block::Plain(inlines) | Block::Para(inlines)] => {
                        !shape::contains_line_break(inlines)
                    }
                    _ => false,
                };
                if !simple {
                    return false;
                }
                let width = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                let end = column.saturating_add(width).min(columns);
                covering.push((column..end, cell.row_span.max(1)));
                column = end;
            }
            for (range, height) in covering {
                covered[range].fill(height);
            }
            for left in &mut covered {
                *left = (*left - 1).max(0);
            }
        }
    }
    true
}

/// A row with a cell of several lines. Further lines start below the cell, and
/// what follows it continues its last line.
fn multiline_pipe_row(cells: &[Doc], widths: Option<&[usize]>, alignments: &[Alignment]) -> Doc {
    let mut row = Doc::from("|");
    for (column, (cell, alignment)) in cells.iter().zip(alignments).enumerate() {
        let contents = if *alignment == Alignment::Right {
            cat![cell.clone(), " "]
        } else {
            cat![" ", cell.clone(), " "]
        };
        let Some(widths) = widths else {
            row.push(cat![" ", cell.clone().nowrap(), " |"]);
            continue;
        };
        let width = widths[column] + 2;
        let mut lines: Vec<String> = Vec::new();
        let rendered = contents.render(None);
        // Line ends do not count at the start of a cell.
        for line in rendered.trim_start_matches('\n').split('\n') {
            let missing = width.saturating_sub(crate::layout::width(line));
            let before = match alignment {
                Alignment::Right => missing,
                Alignment::Center => missing / 2,
                Alignment::Default | Alignment::Left => 0,
            };
            let after = missing - before;
            lines.push(format!("{}{line}{}", " ".repeat(before), " ".repeat(after)));
        }
        row.push(cat![Node::Rect(width, lines), Node::Text("|".into())]);
    }
    cat![row, cr()]
}

impl Renderer<'_> {
    pub(super) fn table(&mut self, table: &Table) -> Result<Doc, FormatError> {
        let outer = std::mem::replace(&mut self.in_list, false);
        let result = self.table_with_caption(table);
        self.in_list = outer;
        result
    }

    fn table_with_caption(&mut self, table: &Table) -> Result<Doc, FormatError> {
        let caption_inlines = crate::wiki::blocks_to_inlines(&table.caption.long);
        // An HTML table has the notes of its caption, which are listed below too.
        let mut caption = self.inlines(&caption_inlines)?;
        if !is_empty_attr(&table.attr) && !caption.is_empty() {
            caption.push(cat![
                space(),
                escape::breakable_attributes(&table.attr, &self.options.identifier_prefix)
            ]);
        }
        let caption = if caption.is_empty() {
            caption
        } else if self.on("table_captions") {
            cat![blankline(), ": ", caption, blankline()]
        } else {
            cat![blankline(), caption, blankline()]
        };
        // This blank line counts in a MultiMarkdown title block.
        let pipe_caption = if caption.is_empty() {
            blankline()
        } else {
            caption.clone()
        };
        let relative = table
            .columns
            .iter()
            .any(|column| column.width.is_some_and(|width| width > 0.0));
        let spans = has_spans(table);
        let flat = !spans
            && table.foot.rows.is_empty()
            && shape::all_rows(table)
                .flat_map(|row| &row.cells)
                .all(|cell| {
                    cell.blocks
                        .iter()
                        .all(|block| matches!(block, Block::Plain(_)))
                });
        let simple = shape::has_simple_cells(table) && !spans;
        let headed = table
            .head
            .rows
            .first()
            .is_some_and(|row| row.cells.iter().any(|cell| !cell.blocks.is_empty()));
        let markua = self.variant == Variant::Markua;
        let plain = |renderer: &Self, extension: &str| !markua && renderer.on(extension);
        if simple && !relative && plain(self, "simple_tables") && table.foot.rows.is_empty() {
            // A table without columns writes nothing, but the blank line before it stays.
            if table.columns.is_empty() {
                let empty = Doc::from(Node::Lines(String::new()));
                return Ok(cat![empty, nest(2, caption), blankline()]);
            }
            let body = self.dashed_table(table, headed, false)?;
            return Ok(cat![nest(2, body), nest(2, caption), blankline()]);
        }
        // Only a grid keeps the foot apart.
        let has_grid_foot = !table.foot.rows.is_empty() && plain(self, "grid_tables");
        if simple && !relative && !has_grid_foot && (markua || self.on("pipe_tables")) {
            return Ok(cat![self.pipe_table(table)?, pipe_caption, blankline()]);
        }
        if flat && shape::body_rows(table).next().is_some() && plain(self, "multiline_tables") {
            let body = self.dashed_table(table, headed, true)?;
            return Ok(cat![nest(2, body), nest(2, caption), blankline()]);
        }
        if plain(self, "grid_tables") {
            return Ok(cat![self.grid(table)?, caption, blankline()]);
        }
        let spans_expand = markua || !self.on("raw_html");
        let pipe_cells = if markua {
            has_simple_visible_cells(table)
        } else {
            simple || (spans_expand && shape::has_simple_cells(table))
        };
        if pipe_cells && (markua || self.on("pipe_tables")) {
            return Ok(cat![self.pipe_table(table)?, pipe_caption, blankline()]);
        }
        if !markua && self.on("raw_html") {
            let block = Block::Table(Box::new(table.clone()));
            let html = html::block(&block, self.options, self.context)?;
            return Ok(cat![
                text(&super::blank_lines_as_references(&html)),
                blankline()
            ]);
        }
        Ok(cat!["[TABLE]", caption, blankline()])
    }

    fn cell(&mut self, cell: &Cell) -> Result<Doc, FormatError> {
        let contents = match cell.blocks.as_slice() {
            [Block::Plain(inlines)] => {
                let leading = inlines
                    .iter()
                    .take_while(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
                    .count();
                if self.variant == Variant::Plain {
                    self.blocks(&cell.blocks)?
                } else {
                    // One node for each space, which a dashed table drops again.
                    // The empty node keeps it from dropping literal spaces.
                    let mut contents = Doc::default();
                    for _ in 0..leading {
                        contents.push(text(" "));
                    }
                    contents.push(crate::layout::Node::Text(String::new()));
                    contents.push(if leading == 0 {
                        self.blocks(&cell.blocks)?
                    } else {
                        self.inlines(&inlines[leading..])?
                    });
                    contents
                }
            }
            _ => {
                let contents = self.blocks(&cell.blocks)?;
                if self.variant == Variant::Markua
                    && matches!(contents.nodes().first(), Some(Node::Cr))
                {
                    cat![Node::Text(String::new()), contents]
                } else {
                    contents
                }
            }
        };
        Ok(contents.chomp_breaks().nestle())
    }

    /// Every row's cells by column; positions covered by a span stay empty.
    fn rows(&mut self, table: &Table) -> Result<Vec<Vec<Doc>>, FormatError> {
        let columns = table.columns.len();
        let mut rows = Vec::new();
        for section in shape::row_sections(table) {
            // Rows for which each column is still covered from above.
            let mut covered = vec![0i64; columns];
            for row in section {
                let mut cells = vec![Doc::default(); columns];
                let mut column = 0;
                let mut covering = Vec::new();
                for cell in &row.cells {
                    while column < columns && covered[column] > 0 {
                        column += 1;
                    }
                    if column == columns {
                        break;
                    }
                    cells[column] = self.cell(cell)?;
                    let width = usize::try_from(cell.column_span).unwrap_or(1).max(1);
                    let end = column.saturating_add(width).min(columns);
                    covering.push((column..end, cell.row_span.max(1)));
                    column = end;
                }
                for (range, height) in covering {
                    covered[range].fill(height);
                }
                for left in &mut covered {
                    *left = (*left - 1).max(0);
                }
                rows.push(cells);
            }
        }
        Ok(rows)
    }

    /// The heading cells (blank without a head) and the remaining rows.
    fn head_and_body(&mut self, table: &Table) -> Result<(Vec<Doc>, Vec<Vec<Doc>>), FormatError> {
        let mut rows = self.rows(table)?;
        let head = if table.head.rows.is_empty() {
            vec![Doc::default(); table.columns.len()]
        } else {
            rows.remove(0)
        };
        Ok((head, rows))
    }

    /// Simple and multiline tables: columns marked by dashes.
    fn dashed_table(
        &mut self,
        table: &Table,
        headed: bool,
        multiline: bool,
    ) -> Result<Doc, FormatError> {
        let (head, rows) = self.head_and_body(table)?;
        let unwrapped = self.options.wrap == WrapMode::None;
        let is_unsized = table.columns.iter().all(|column| column.width.is_none());
        // Pandoc measures relative widths against one column less.
        let available = self.options.columns.saturating_sub(1);
        let widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                let cells = || std::iter::once(&head).chain(&rows).map(|row| &row[column]);
                let full = cells().map(Doc::offset).max().unwrap_or(0) + 2;
                if !multiline || is_unsized {
                    return full;
                }
                let least = cells()
                    .map(|cell| {
                        // Leading spaces cancel out in pairs here.
                        let mut contents = cell.clone();
                        let spaces = contents.trim_start_text_spaces();
                        contents.min_offset() + spaces % 2
                    })
                    .max()
                    .unwrap_or(0)
                    + 2;
                let share = table.columns[column].width.unwrap_or(0.0).clamp(0.0, 1e4);
                let share = (share * available as f64).floor() as usize;
                if unwrapped {
                    full.max(share)
                } else {
                    least.max(share)
                }
            })
            .collect();
        // Simple tables use leading cell spaces for sizing, then render them as padding.
        let line = |cells: &[Doc]| {
            let mut line = Doc::default();
            for (index, cell) in cells.iter().enumerate() {
                if index > 0 {
                    line.push(fill(" "));
                }
                let mut contents = cell.clone();
                let leading_spaces = contents.trim_start_text_spaces();
                // The empty node that guards literal spaces would also keep
                // the layout spaces behind it.
                if matches!(contents.nodes().first(), Some(crate::layout::Node::Text(text)) if text.is_empty())
                {
                    contents.nodes_mut().remove(0);
                    contents.trim_start();
                }
                if self.variant == Variant::Plain
                    && leading_spaces > 0
                    && contents
                        .nodes()
                        .iter()
                        .all(|node| *node == crate::layout::Node::Space)
                {
                    contents.keep_trailing_spaces();
                }
                line.push(rect(
                    justify(table.columns[index].alignment),
                    widths[index],
                    &contents,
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

    fn pipe_table(&mut self, table: &Table) -> Result<Doc, FormatError> {
        let (head, rows) = self.head_and_body(table)?;
        // A column also makes room for spaces at the end of a cell, which the
        // rendered text no longer has.
        let offsets: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                let cells = std::iter::once(&head).chain(&rows);
                cells.map(|row| row[column].offset()).max().unwrap_or(0)
            })
            .collect();
        let mut widths: Vec<usize> = (0..table.columns.len())
            .map(|column| {
                std::iter::once(&head)
                    .chain(&rows)
                    .flat_map(|row| {
                        let cell = row[column].render(None);
                        let widths: Vec<usize> =
                            cell.split('\n').map(crate::layout::width).collect();
                        widths
                    })
                    .max()
                    .unwrap_or(0)
                    .max(offsets[column])
                    .max(3)
            })
            .collect();
        let total: usize = widths.iter().sum();
        let aligned = total <= self.options.columns;
        // The rule gives the relative widths as soon as a line with its bars
        // is too long, which is before the cells stop being aligned.
        let borders = table.columns.len() + 1;
        let available = self.options.columns.saturating_sub(borders);
        let relative = table
            .columns
            .iter()
            .any(|column| column.width.is_some_and(|width| width > 0.0));
        let shares = || -> Vec<usize> {
            table
                .columns
                .iter()
                .map(|column| match column.width {
                    Some(share) if self.variant == Variant::Markdown => {
                        (share.clamp(0.0, 1.0) * available as f64) as usize
                    }
                    None if relative && self.variant == Variant::Markdown => 0,
                    _ => 2,
                })
                .collect()
        };
        if !aligned {
            widths = shares();
        }
        let ruled = if aligned && relative && total > available && self.variant == Variant::Markdown
        {
            shares()
        } else {
            widths.clone()
        };
        let alignments: Vec<Alignment> = table
            .columns
            .iter()
            .map(|column| column.alignment)
            .collect();
        let line = |cells: &[Doc]| {
            let texts: Vec<String> = cells.iter().map(|cell| cell.render(None)).collect();
            if texts.iter().any(|text| text.contains('\n')) {
                return multiline_pipe_row(cells, aligned.then_some(&widths), &alignments);
            }
            let mut line = String::from("|");
            for (index, cell) in texts.iter().enumerate() {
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
            if cells.is_empty() {
                line.push('|');
            }
            cat![line, cr()]
        };
        let mut rule = String::from("|");
        for (column, width) in table.columns.iter().zip(&ruled) {
            rule.push_str(&match column.alignment {
                Alignment::Default => "-".repeat(width + 2),
                Alignment::Left => format!(":{}", "-".repeat(width + 1)),
                Alignment::Right => format!("{}:", "-".repeat(width + 1)),
                Alignment::Center => format!(":{}:", "-".repeat(*width)),
            });
            rule.push('|');
        }
        if table.columns.is_empty() {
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
