//! Wikitable assembly: cell attributes, column specifications and the
//! pandoc-types table normalization (row/column span clipping and padding).
use super::inlines::restore_note_paragraphs;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Row, Table, TableBody, TableFoot, TableHead,
};

/// One parsed cell with its raw `key=value` attributes.
pub(super) struct ParsedCell {
    pub attributes: Vec<(String, String)>,
    pub blocks: Vec<Block>,
}

impl ParsedCell {
    fn lookup(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    fn alignment(&self) -> Alignment {
        match self.lookup("align") {
            Some("left") => Alignment::Left,
            Some("right") => Alignment::Right,
            Some("center") => Alignment::Center,
            _ => Alignment::Default,
        }
    }

    fn span(&self, key: &str) -> i64 {
        self.lookup(key)
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(1)
    }

    fn width(&self) -> f64 {
        self.lookup("width").and_then(parse_width).unwrap_or(0.0)
    }

    fn attr(&self) -> Attr {
        let mut attr = Attr::empty();
        if let Some(identifier) = self.lookup("id") {
            attr.identifier = identifier.to_owned();
        }
        if let Some(classes) = self.lookup("class") {
            attr.classes = classes.split_whitespace().map(str::to_owned).collect();
        }
        for (key, value) in &self.attributes {
            if matches!(
                key.as_str(),
                "id" | "class" | "align" | "colspan" | "rowspan"
            ) {
                continue;
            }
            let key = key.strip_prefix("data-").unwrap_or(key);
            attr.key_values.push((key.to_owned(), value.clone()));
        }
        attr
    }
}

/// The reader's percentage parser: `NN%` becomes the decimal `0.NN`.
pub(super) fn parse_width(value: &str) -> Option<f64> {
    let digits = value.strip_suffix('%')?;
    if !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    format!("0.{digits}").parse().ok()
}

pub(super) struct ParsedTable {
    pub width: f64,
    pub caption: Vec<folio_core::model::Inline>,
    pub has_header: bool,
    pub rows: Vec<Vec<ParsedCell>>,
}

pub(super) fn build(parsed: ParsedTable) -> Block {
    let first = parsed.rows.first().map_or(&[][..], Vec::as_slice);
    let span = |cell: &ParsedCell| cell.span("colspan").max(1);
    let width = first.iter().fold(0_usize, |sum, cell| {
        sum.saturating_add(usize::try_from(span(cell)).unwrap_or(usize::MAX))
    });
    let may_fill = crate::table_fill::may_fill(parsed.rows.len(), width);
    let mut specs: Vec<(Alignment, f64)> = Vec::new();
    if may_fill {
        for cell in first {
            let span = span(cell);
            let width = cell.width() / span as f64;
            for _ in 0..span {
                specs.push((cell.alignment(), width));
            }
        }
    }
    let widths: Vec<f64> = specs
        .iter()
        .map(|(_, width)| parsed.width * width)
        .collect();
    let rest_width = parsed.width - widths.iter().fold(0.0, |sum, width| sum + width);
    let zero_columns = widths.iter().filter(|width| **width == 0.0).count();
    let default_width = if zero_columns == 0 || zero_columns == widths.len() {
        None
    } else {
        Some(rest_width / zero_columns as f64)
    };
    let columns: Vec<ColumnSpec> = specs
        .iter()
        .zip(&widths)
        .map(|((alignment, _), width)| ColumnSpec {
            alignment: *alignment,
            width: if *width > 0.0 {
                Some(*width)
            } else {
                default_width
            },
        })
        .collect();

    let mut rows: Vec<Row> = parsed
        .rows
        .into_iter()
        .map(|cells| Row {
            attr: Attr::empty(),
            cells: cells
                .into_iter()
                .map(|cell| {
                    let alignment = cell.alignment();
                    let row_span = cell.span("rowspan");
                    let column_span = cell.span("colspan");
                    let attr = cell.attr();
                    Cell {
                        attr,
                        alignment,
                        row_span,
                        column_span,
                        blocks: cell.blocks,
                    }
                })
                .collect(),
        })
        .collect();
    let head_rows = if parsed.has_header && !rows.is_empty() {
        vec![rows.remove(0)]
    } else {
        Vec::new()
    };
    let width = columns.len();
    let mut head_rows = normalize_section(width, head_rows);
    let mut body_rows = normalize_section(width, rows);
    // Cells that are all single paragraphs (judged after clipping to the
    // column count) become `Plain`.
    let plain_cells = head_rows
        .iter()
        .chain(&body_rows)
        .flat_map(|row| &row.cells)
        .all(|cell| cell.blocks.is_empty() || matches!(cell.blocks.as_slice(), [Block::Para(_)]));
    let mut caption_inlines = parsed.caption;
    if plain_cells {
        restore_note_paragraphs(&mut caption_inlines);
        for cell in head_rows
            .iter_mut()
            .chain(body_rows.iter_mut())
            .flat_map(|row| row.cells.iter_mut())
        {
            if let [Block::Para(inlines)] = cell.blocks.as_mut_slice() {
                restore_note_paragraphs(inlines);
                let inlines = std::mem::take(inlines);
                cell.blocks = vec![Block::Plain(inlines)];
            }
        }
    }
    let caption = if caption_inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(caption_inlines)]
    };
    Block::Table(Box::new(Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: caption,
        },
        columns,
        head: TableHead {
            attr: Attr::empty(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }))
}

fn empty_cell() -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks: Vec::new(),
    }
}

/// Clip spans to the section and fill every row to exactly `width` columns,
/// accounting for cells that hang down from earlier rows. The caller has
/// counted the grid.
fn normalize_section(width: usize, rows: Vec<Row>) -> Vec<Row> {
    let total = rows.len();
    let mut hang = vec![1_i64; width];
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| {
            let remaining = (total - index) as i64;
            let mut cells = row.cells.into_iter().map(|mut cell| {
                cell.row_span = cell.row_span.min(remaining).max(1);
                cell.column_span = cell.column_span.max(1);
                cell
            });
            let mut filled = Vec::new();
            let mut column = 0;
            while column < width {
                if hang[column] > 1 {
                    hang[column] -= 1;
                    column += 1;
                    continue;
                }
                let mut cell = cells.next().unwrap_or_else(empty_cell);
                let mut free = 0;
                while column + free < width
                    && hang[column + free] <= 1
                    && (free as i64) < cell.column_span
                {
                    free += 1;
                }
                cell.column_span = free as i64;
                for slot in &mut hang[column..column + free] {
                    *slot = cell.row_span;
                }
                column += free;
                filled.push(cell);
            }
            Row {
                attr: row.attr,
                cells: filled,
            }
        })
        .collect()
}
