//! Tables.

use super::super::table::place_rows;
use super::super::tags::{Open, Tag};
use super::builder::is_space;
use super::parser::{Parser, attributes};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, Row, Table, TableBody, TableFoot,
    TableHead,
};

/// Columns a table may have; spans in the source are not trusted.
const MAX_COLUMNS: usize = 4096;

struct SourceRow {
    attr: Attr,
    cells: Vec<Cell>,
    /// For each cell, whether it is a header cell.
    headers: Vec<bool>,
}

impl SourceRow {
    fn is_header(&self) -> bool {
        self.headers.iter().all(|header| *header)
    }
}

#[derive(Default)]
struct SourceSection {
    attr: Option<Attr>,
    rows: Vec<SourceRow>,
}

enum ColumnWidth {
    Unknown,
    Share(f64),
    Rest,
}

impl<'a> Parser<'a> {
    /// The table after its start tag. The inner value is empty when the table
    /// has no rows; there is none at all when something else stands between
    /// its parts.
    pub fn table(&mut self, open: &Open) -> Option<Option<Block>> {
        self.position.in_list = false;
        let mut caption = Vec::new();
        self.skip_between_parts();
        if self.starts("caption") {
            self.index += 1;
            caption = self.blocks_until_end_of("caption");
            self.skip_between_parts();
        }
        let widths = self.column_widths();
        let mut head = SourceSection::default();
        let mut foot = SourceSection::default();
        let mut bodies: Vec<SourceSection> = Vec::new();
        loop {
            self.skip_between_parts();
            if self.error.is_some() {
                return None;
            }
            match self.peek()? {
                Tag::Close(name) if name == "table" => {
                    self.index += 1;
                    break;
                }
                Tag::Open(part) => match part.name.as_str() {
                    "thead" if head.attr.is_none() && bodies.is_empty() => {
                        head = self.table_section(part)?;
                    }
                    "tfoot" if foot.attr.is_none() => foot = self.table_section(part)?,
                    "tbody" => bodies.push(self.table_section(part)?),
                    "tr" if foot.attr.is_none() || bodies.is_empty() => {
                        let rows = self.table_rows("table")?;
                        bodies.push(SourceSection { attr: None, rows });
                    }
                    _ => return None,
                },
                _ => return None,
            }
        }
        // Without a head, a leading row of header cells is one.
        if head.attr.is_none()
            && let Some(first) = bodies.first_mut()
            && first.attr.is_none()
            && first.rows.first().is_some_and(SourceRow::is_header)
        {
            head.rows.push(first.rows.remove(0));
            if first.rows.is_empty() {
                bodies.remove(0);
            }
        }
        let is_empty = bodies.iter().all(|body| body.rows.is_empty())
            && foot.rows.is_empty()
            && (head.attr.is_none() || head.rows.is_empty())
            && head.rows.iter().all(|row| row.cells.is_empty());
        if is_empty {
            // A caption alone is only text.
            return caption.is_empty().then_some(None);
        }
        Some(Some(Block::Table(Box::new(assemble(
            attributes(open, &[]),
            caption,
            &widths,
            head,
            bodies,
            foot,
        )))))
    }

    fn starts(&self, name: &str) -> bool {
        matches!(self.peek(), Some(Tag::Open(open)) if open.name == name)
    }

    fn skip_between_parts(&mut self) {
        while self.peek().is_some_and(|tag| match tag {
            Tag::Text(text) => text.chars().all(is_space),
            Tag::Comment(_) | Tag::Declaration(_) => true,
            Tag::Open(_) | Tag::Close(_) => false,
        }) {
            self.index += 1;
        }
    }

    fn column_widths(&mut self) -> Vec<ColumnWidth> {
        let mut widths = Vec::new();
        loop {
            self.skip_between_parts();
            match self.peek() {
                Some(Tag::Open(open)) if open.name == "col" => {
                    let span = open
                        .attribute("span")
                        .and_then(|span| span.parse::<usize>().ok())
                        .unwrap_or(1)
                        .min(MAX_COLUMNS - widths.len());
                    widths.extend((0..span).map(|_| column_width(open)));
                }
                Some(Tag::Open(open)) if open.name == "colgroup" => {}
                Some(Tag::Close(name)) if matches!(name.as_str(), "col" | "colgroup") => {}
                _ => return widths,
            }
            self.index += 1;
        }
    }

    fn table_section(&mut self, open: &Open) -> Option<SourceSection> {
        self.index += 1;
        let rows = self.table_rows(&open.name)?;
        Some(SourceSection {
            attr: Some(attributes(open, &[])),
            rows,
        })
    }

    /// Rows up to the end of a section, or of the implied section when
    /// `section` is the table itself.
    fn table_rows(&mut self, section: &str) -> Option<Vec<SourceRow>> {
        let mut rows = Vec::new();
        loop {
            self.skip_between_parts();
            match self.peek()? {
                Tag::Open(open) if open.name == "tr" => {
                    self.index += 1;
                    rows.push(self.table_row(open)?);
                }
                Tag::Open(open) if matches!(open.name.as_str(), "tbody" | "tfoot" | "thead") => {
                    if section == "table" {
                        return Some(rows);
                    }
                    // A section goes on until its end tag.
                    self.index += 1;
                }
                Tag::Close(name) if name == "table" => return Some(rows),
                Tag::Close(name) if name == section => {
                    self.index += 1;
                    return Some(rows);
                }
                _ => return None,
            }
        }
    }

    fn table_row(&mut self, open: &Open) -> Option<SourceRow> {
        let mut row = SourceRow {
            attr: attributes(open, &[]),
            cells: Vec::new(),
            headers: Vec::new(),
        };
        loop {
            self.skip_between_parts();
            self.peek()?;
            if self.at_end_of("tr").is_some() {
                row.cells.shrink_to_fit();
                return Some(row);
            }
            match self.peek()? {
                Tag::Open(open) if matches!(open.name.as_str(), "td" | "th") => {
                    self.index += 1;
                    let blocks = self.blocks_until_end_of(&open.name);
                    if self.error.is_some() {
                        return None;
                    }
                    row.headers.push(open.name == "th");
                    row.cells.push(table_cell(open, blocks));
                }
                _ => return None,
            }
        }
    }
}

fn column_width(open: &Open) -> ColumnWidth {
    let from_style = open
        .attribute("style")
        .and_then(|style| super::parser::style_property(style, "width"));
    let Some(width) = from_style.or_else(|| open.attribute("width")) else {
        return ColumnWidth::Unknown;
    };
    if width == "*" {
        return ColumnWidth::Rest;
    }
    width
        .strip_suffix('%')
        .and_then(|percent| percent.trim().parse::<f64>().ok())
        .filter(|percent| percent.is_finite())
        .map_or(ColumnWidth::Unknown, |percent| {
            ColumnWidth::Share(percent / 100.0)
        })
}

fn alignment(name: &str) -> Option<Alignment> {
    match name {
        "left" => Some(Alignment::Left),
        "right" => Some(Alignment::Right),
        "center" => Some(Alignment::Center),
        _ => None,
    }
}

fn table_cell(open: &Open, blocks: Vec<Block>) -> Cell {
    let mut attr = attributes(open, &["align", "colspan", "rowspan"]);
    let style = open.attribute("style").unwrap_or_default();
    let from_style = super::parser::style_property(style, "text-align").and_then(alignment);
    attr.key_values.retain_mut(|(name, value)| {
        if name != "style" {
            return true;
        }
        *value = style
            .split(';')
            .filter_map(|declaration| declaration.split_once(':'))
            .map(|(name, value)| (name.trim(), value.trim()))
            .filter(|(name, _)| *name != "text-align")
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("; ");
        !value.is_empty()
    });
    let span = |name: &str| {
        open.attribute(name)
            .and_then(|span| span.trim().parse::<i64>().ok())
            .unwrap_or(1)
            .clamp(0, MAX_COLUMNS as i64)
    };
    Cell {
        attr,
        alignment: open
            .attribute("align")
            .and_then(alignment)
            .or(from_style)
            .unwrap_or(Alignment::Default),
        row_span: span("rowspan"),
        column_span: span("colspan"),
        blocks,
    }
}

/// Whether a cell needs more than one line of text.
fn is_complex(cell: &Cell) -> bool {
    match cell.blocks.as_slice() {
        [] => false,
        [Block::Plain(inlines) | Block::Para(inlines)] => inlines
            .iter()
            .any(|inline| matches!(inline, Inline::LineBreak)),
        _ => true,
    }
}

/// Columns the rows of one section take up, with spans from rows above.
fn column_count(rows: &[SourceRow]) -> usize {
    let mut carried: Vec<(i64, usize)> = Vec::new();
    let mut count = 0;
    for row in rows {
        let from_above = carried.iter().map(|(_, columns)| *columns).sum::<usize>();
        let own = row
            .cells
            .iter()
            .map(|cell| usize::try_from(cell.column_span).unwrap_or(0))
            .sum::<usize>();
        count = count.max(from_above + own);
        carried.retain_mut(|(rows, _)| {
            *rows -= 1;
            *rows > 0
        });
        for cell in &row.cells {
            if cell.row_span > 1 {
                carried.push((
                    cell.row_span - 1,
                    usize::try_from(cell.column_span).unwrap_or(0),
                ));
            }
        }
    }
    count.min(MAX_COLUMNS)
}

/// Leading columns that hold header cells in every row.
fn row_head_columns(rows: &[SourceRow], columns: usize) -> usize {
    let mut above = vec![(0_i64, false); columns];
    let mut result = None;
    for row in rows {
        let mut headers = row.headers.iter().zip(&row.cells);
        let mut column = 0;
        while column < columns {
            if above[column].0 > 0 {
                above[column].0 -= 1;
                column += 1;
                continue;
            }
            let Some((header, cell)) = headers.next() else {
                above[column] = (0, false);
                column += 1;
                continue;
            };
            let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
            for state in above.iter_mut().skip(column).take(span) {
                *state = (cell.row_span - 1, *header);
            }
            column += span;
        }
        let count = above.iter().take_while(|(_, header)| *header).count();
        match result {
            Some(previous) if previous != count => return 0,
            _ => result = Some(count),
        }
    }
    result.unwrap_or(0)
}

fn split_rows(rows: Vec<SourceRow>) -> (Vec<Row>, Vec<Vec<bool>>) {
    rows.into_iter()
        .map(|row| {
            (
                Row {
                    attr: row.attr,
                    cells: row.cells,
                },
                row.headers,
            )
        })
        .unzip()
}

/// Rows with spans cut to the grid and missing cells filled in.
fn normalized(rows: Vec<Row>, columns: usize, head_columns: usize) -> Vec<Row> {
    let spans = place_rows(&rows, columns, head_columns)
        .into_iter()
        .map(|placed| {
            placed
                .into_iter()
                .map(|placed| (placed.row_span, placed.column_span))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    rows.into_iter()
        .zip(spans)
        .map(|(row, spans)| {
            let mut cells = row.cells.into_iter();
            Row {
                attr: row.attr,
                cells: spans
                    .into_iter()
                    .map(|(row_span, column_span)| Cell {
                        row_span: i64::try_from(row_span).unwrap_or(1),
                        column_span: i64::try_from(column_span).unwrap_or(1),
                        ..cells.next().unwrap_or_else(|| Cell {
                            attr: Attr::empty(),
                            alignment: Alignment::Default,
                            row_span: 1,
                            column_span: 1,
                            blocks: Vec::new(),
                        })
                    })
                    .collect(),
            }
        })
        .collect()
}

fn assemble(
    attr: Attr,
    caption: Vec<Block>,
    widths: &[ColumnWidth],
    head: SourceSection,
    bodies: Vec<SourceSection>,
    foot: SourceSection,
) -> Table {
    let sections = || {
        [&head]
            .into_iter()
            .chain(&bodies)
            .chain([&foot])
            .map(|section| section.rows.as_slice())
    };
    let columns = sections().map(column_count).max().unwrap_or(0);
    let rows = sections().map(<[SourceRow]>::len).sum();
    if !crate::table_fill::may_fill(rows, columns) {
        return Table {
            attr,
            caption: Caption {
                short: None,
                long: caption,
            },
            columns: Vec::new(),
            head: TableHead {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
            bodies: Vec::new(),
            foot: TableFoot {
                attr: Attr::empty(),
                rows: Vec::new(),
            },
        };
    }
    let mut alignments = Vec::with_capacity(columns);
    let first_row = bodies.iter().flat_map(|body| &body.rows).next();
    for cell in first_row.into_iter().flat_map(|row| &row.cells) {
        let span = usize::try_from(cell.column_span).unwrap_or(1);
        alignments.extend(std::iter::repeat_n(cell.alignment, span));
    }
    alignments.resize(columns, Alignment::Default);
    let known = widths
        .iter()
        .map(|width| match width {
            ColumnWidth::Share(share) => *share,
            _ => 0.0,
        })
        .sum::<f64>();
    let rest_columns = widths
        .iter()
        .filter(|width| matches!(width, ColumnWidth::Rest))
        .count();
    let has_widths = widths
        .iter()
        .any(|width| !matches!(width, ColumnWidth::Unknown));
    let is_multiline = sections()
        .flatten()
        .flat_map(|row| &row.cells)
        .any(is_complex);
    let column_specs = alignments
        .into_iter()
        .enumerate()
        .map(|(index, alignment)| ColumnSpec {
            alignment,
            width: match widths.get(index) {
                _ if !has_widths => is_multiline.then(|| 1.0 / columns as f64),
                Some(ColumnWidth::Share(share)) => Some(*share),
                Some(ColumnWidth::Rest) => Some((1.0 - known).max(0.0) / rest_columns as f64),
                Some(ColumnWidth::Unknown) | None => None,
            },
        })
        .collect();
    let attr_of = |attr: Option<Attr>| attr.unwrap_or_else(Attr::empty);
    let bodies = bodies
        .into_iter()
        .map(|mut body| {
            let leading = body.rows.iter().take_while(|row| row.is_header()).count();
            let rows = body.rows.split_off(leading);
            let head_columns = row_head_columns(&rows, columns);
            let intermediate_head = split_rows(body.rows).0;
            let rows = split_rows(rows).0;
            TableBody {
                attr: attr_of(body.attr),
                row_head_columns: i64::try_from(head_columns).unwrap_or(0),
                intermediate_head: normalized(intermediate_head, columns, 0),
                body_rows: normalized(rows, columns, head_columns),
            }
        })
        .collect();
    Table {
        attr,
        caption: Caption {
            short: None,
            long: caption,
        },
        columns: column_specs,
        head: TableHead {
            attr: attr_of(head.attr),
            rows: normalized(split_rows(head.rows).0, columns, 0),
        },
        bodies,
        foot: TableFoot {
            attr: attr_of(foot.attr),
            rows: normalized(split_rows(foot.rows).0, columns, 0),
        },
    }
}
