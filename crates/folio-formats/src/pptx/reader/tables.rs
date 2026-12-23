//! Tables of the document model from tables, charts and their data.
use super::text::plain_text;
use crate::docx::xml::Element;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, Row, Table, TableBody, TableFoot,
    TableHead,
};

/// PowerPoint tables have at most 75 columns.
const MAX_COLUMN_SPAN: usize = 1000;

pub(super) fn cell(blocks: Vec<Inline>, row_span: usize, column_span: usize) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: row_span as _,
        column_span: column_span as _,
        blocks: vec![Block::Plain(blocks)],
    }
}

/// A table whose first row is its head.
pub(super) fn table(columns: usize, head: Row, body: Vec<Row>, caption: Vec<Block>) -> Block {
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: caption,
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
            rows: vec![head],
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: body,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}

fn is_set(cell: &Element, name: &str) -> bool {
    matches!(cell.attr(name), Some("1" | "true"))
}

/// Rows of the head or the body. Cells that repeat a merged one are dropped,
/// unless the merged cell is in the head: then they stay as empty cells.
fn section(rows: &[&Element], columns: usize) -> Vec<Row> {
    let mut starts_here = vec![false; columns];
    let mut section = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let mut cells = Vec::new();
        let source = row.elements().filter(|child| child.name == "a:tc");
        for (column, source) in source.enumerate() {
            let has_start = starts_here.get(column).copied().unwrap_or(true);
            if is_set(source, "vMerge") {
                if !has_start {
                    cells.push(cell(Vec::new(), 1, 1));
                }
                continue;
            }
            if let Some(start) = starts_here.get_mut(column) {
                *start = true;
            }
            if is_set(source, "hMerge") {
                continue;
            }
            let span = |name: &str, limit: usize| {
                source
                    .attr(name)
                    .and_then(|span| span.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, limit)
            };
            let content = source.child("a:txBody").map(plain_text).unwrap_or_default();
            cells.push(cell(
                content,
                span("rowSpan", rows.len() - index),
                span("gridSpan", MAX_COLUMN_SPAN),
            ));
        }
        cells.shrink_to_fit();
        section.push(Row {
            attr: Attr::empty(),
            cells,
        });
    }
    section
}

pub(super) fn drawing_table(source: &Element) -> Option<Block> {
    let rows: Vec<&Element> = source
        .elements()
        .filter(|child| child.name == "a:tr")
        .collect();
    let (head, body) = rows.split_at_checked(1)?;
    let columns = head[0]
        .elements()
        .filter(|child| child.name == "a:tc")
        .count();
    let head = section(head, columns).pop()?;
    Some(table(columns, head, section(body, columns), Vec::new()))
}
