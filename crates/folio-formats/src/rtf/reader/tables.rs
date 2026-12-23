//! Tables under construction, which can nest inside each other's cells.
use super::super::FORMAT;
use crate::registry::FormatError;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Row, Table, TableBody, TableFoot, TableHead,
};

/// Each table level adds two levels to the document tree.
const MAX_TABLE_DEPTH: usize = 200;

#[derive(Default)]
pub(super) struct TableStack {
    /// Open tables in increasing order of level.
    open: Vec<OpenTable>,
}

struct OpenTable {
    level: usize,
    rows: Vec<Vec<Vec<Block>>>,
    cell: Vec<Block>,
}

impl OpenTable {
    fn new(level: usize) -> Self {
        Self {
            level,
            rows: Vec::new(),
            cell: Vec::new(),
        }
    }

    fn into_block(mut self) -> Option<Block> {
        self.rows.retain(|row| !row.is_empty());
        let columns = self.rows.iter().map(Vec::len).max()?;
        let rows = self
            .rows
            .into_iter()
            .map(|mut cells| {
                cells.resize_with(crate::table_fill::row_width(cells.len(), columns), Vec::new);
                Row {
                    attr: Attr::empty(),
                    cells: cells.into_iter().map(cell).collect(),
                }
            })
            .collect();
        Some(Block::Table(Box::new(Table {
            attr: Attr::empty(),
            caption: Caption {
                short: None,
                long: Vec::new(),
            },
            columns: vec![
                ColumnSpec {
                    alignment: Alignment::Default,
                    width: None,
                };
                columns
            ],
            head: TableHead {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
            bodies: vec![TableBody {
                attr: Attr::empty(),
                row_head_columns: 0,
                intermediate_head: Vec::new(),
                body_rows: rows,
            }],
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        })))
    }
}

fn cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}

impl TableStack {
    /// The table at `level`, opened if necessary beneath the deeper ones.
    fn at_level(&mut self, level: usize) -> Result<&mut OpenTable, FormatError> {
        let index = self.open.partition_point(|table| table.level < level);
        if self
            .open
            .get(index)
            .is_none_or(|table| table.level != level)
        {
            if self.open.len() >= MAX_TABLE_DEPTH {
                return Err(FormatError::new(
                    FORMAT,
                    format!("table nesting exceeds the limit of {MAX_TABLE_DEPTH}"),
                ));
            }
            self.open.insert(index, OpenTable::new(level));
        }
        Ok(&mut self.open[index])
    }

    /// Finish the tables deeper than `level` as content of the one at `level`.
    pub(super) fn nest(&mut self, level: usize) -> Result<(), FormatError> {
        if level == 0 {
            return Ok(());
        }
        while self.open.last().is_some_and(|table| table.level > level) {
            let Some(inner) = self.open.pop() else {
                break;
            };
            let parent = self
                .open
                .last()
                .map_or(level, |table| table.level.max(level));
            if let Some(block) = inner.into_block() {
                self.at_level(parent)?.cell.push(block);
            }
        }
        Ok(())
    }

    pub(super) fn add_blocks(
        &mut self,
        level: usize,
        mut blocks: Vec<Block>,
    ) -> Result<(), FormatError> {
        self.at_level(level)?.cell.append(&mut blocks);
        Ok(())
    }

    /// Start a row, which forgets the content of a cell that has not ended.
    pub(super) fn start_row(&mut self, level: usize) -> Result<(), FormatError> {
        let table = self.at_level(level)?;
        table.cell.clear();
        table.rows.push(Vec::new());
        Ok(())
    }

    pub(super) fn end_cell(&mut self, level: usize) -> Result<(), FormatError> {
        self.nest(level)?;
        let table = self.at_level(level)?;
        let cell = std::mem::take(&mut table.cell);
        match table.rows.last_mut() {
            Some(row) => row.push(cell),
            None => table.rows.push(vec![cell]),
        }
        Ok(())
    }

    /// Finish all tables. Text that no cell mark followed is dropped, and so is a
    /// nested table whose enclosing cell never ended.
    pub(super) fn close(&mut self) -> Option<Block> {
        let mut open = std::mem::take(&mut self.open).into_iter();
        let outermost = open.next()?;
        outermost.into_block()
    }
}
