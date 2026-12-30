//! Grid tables (with row and column spans) and simple tables.
use super::Parser;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Row, Table, TableBody, TableFoot, TableHead,
};

struct GridCell {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

impl Parser<'_, '_> {
    pub(super) fn table(&mut self) -> Option<Vec<Block>> {
        let start = self.pos;
        if let Some(table) = self.grid_table() {
            return Some(vec![Block::Table(Box::new(table))]);
        }
        self.pos = start;
        self.simple_table()
            .map(|table| vec![Block::Table(Box::new(table))])
    }

    fn grid_table(&mut self) -> Option<Table> {
        if self.peek() != Some('+') {
            return None;
        }
        let mut lines: Vec<Vec<char>> = Vec::new();
        while matches!(self.peek(), Some('+' | '|')) {
            let line = self.any_line().unwrap_or_default();
            self.st.steps = self.st.steps.saturating_sub(line.len());
            if self.st.steps == 0 {
                return None;
            }
            lines.push(line.trim_end_matches([' ', '\t']).chars().collect());
        }
        let is_border = |line: &[char]| {
            line.first() == Some(&'+') && line.iter().all(|ch| matches!(ch, '+' | '-' | '='))
        };
        if lines.len() < 2
            || !is_border(&lines[0])
            || lines[0].contains(&'=')
            || !is_border(lines.last()?)
        {
            return None;
        }
        let at =
            |row: usize, column: usize| lines.get(row).and_then(|line| line.get(column)).copied();
        let width = lines[0].len();
        let mut cells = Vec::new();
        let mut corners = vec![(0usize, 0usize)];
        let mut done = std::collections::HashSet::new();
        while let Some((top, left)) = corners.pop() {
            if !done.insert((top, left)) || top + 1 >= lines.len() {
                continue;
            }
            let Some((bottom, right)) = scan_cell(&at, top, left, lines.len(), width) else {
                continue;
            };
            cells.push(GridCell {
                top,
                left,
                bottom,
                right,
            });
            corners.push((top, right));
            corners.push((bottom, left));
        }
        if cells.is_empty() {
            return None;
        }
        let mut row_lines: Vec<usize> = cells.iter().flat_map(|c| [c.top, c.bottom]).collect();
        row_lines.sort_unstable();
        row_lines.dedup();
        let mut column_marks: Vec<usize> = cells.iter().flat_map(|c| [c.left, c.right]).collect();
        column_marks.sort_unstable();
        column_marks.dedup();
        if *row_lines.last()? != lines.len() - 1 {
            return None;
        }
        // A double line ends the head. The last two, when the table also ends
        // in one, enclose the foot.
        let double_lines: Vec<usize> = (1..lines.len())
            .filter(|&row| lines[row].first() == Some(&'+') && lines[row].contains(&'='))
            .collect();
        let head_line = double_lines.first().copied();
        let foot_line = match double_lines.as_slice() {
            [.., foot, last] if *last == lines.len() - 1 => Some(*foot),
            _ => None,
        };
        cells.sort_by_key(|cell| (cell.top, cell.left));
        let mut contents = Vec::new();
        let line = self.lines.lines_before(&self.c, self.pos);
        let name = self.st.sources.name.of_part(line);
        for cell in &cells {
            let mut text_lines: Vec<String> = (cell.top + 1..cell.bottom)
                .map(|row| {
                    let line = &lines[row];
                    let end = cell.right.min(line.len());
                    let begin = (cell.left + 1).min(end);
                    line[begin..end]
                        .iter()
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect();
            // Any more space than the one after the border is a quotation's.
            if text_lines
                .iter()
                .all(|line| line.is_empty() || line.starts_with(' '))
            {
                for line in &mut text_lines {
                    *line = line.chars().skip(1).collect();
                }
            }
            let text = text_lines.join("\n") + "\n\n";
            contents.push(self.parse_named_text(name.clone(), &text, false));
        }
        simplify_cells(&mut contents);
        let mut head_rows = Vec::new();
        let mut body_rows = Vec::new();
        let mut foot_rows = Vec::new();
        for (row_index, &row_line) in row_lines.iter().enumerate() {
            // The cells are in reading order.
            let first = cells.partition_point(|cell| cell.top < row_line);
            let row_cells: Vec<Cell> = cells[first..]
                .iter()
                .zip(&contents[first..])
                .take_while(|(cell, _)| cell.top == row_line)
                .map(|(cell, blocks)| Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: span(&row_lines, cell.top, cell.bottom),
                    column_span: span(&column_marks, cell.left, cell.right),
                    blocks: blocks.clone(),
                })
                .collect();
            if row_index + 1 == row_lines.len() {
                break;
            }
            let row = Row {
                attr: Attr::empty(),
                cells: row_cells,
            };
            if head_line.is_some_and(|line| row_line < line) {
                head_rows.push(row);
            } else if foot_line.is_some_and(|line| row_line >= line) {
                foot_rows.push(row);
            } else {
                body_rows.push(row);
            }
        }
        let total = column_marks.last()? - column_marks.first()?;
        let count = column_marks.len() - 1;
        let divisor = (total + count).saturating_sub(2).max(self.st.columns) as f64;
        let columns = column_marks
            .windows(2)
            .map(|pair| ColumnSpec {
                alignment: Alignment::Default,
                width: Some((pair[1] - pair[0]) as f64 / divisor),
            })
            .collect();
        self.blank_lines();
        let mut table = make_table(columns, head_rows, body_rows);
        table.foot.rows = foot_rows;
        Some(table)
    }

    fn dashed_line(&mut self, dash: char) -> Option<Vec<usize>> {
        let mut widths = Vec::new();
        while self.peek() == Some(dash) {
            let start = self.pos;
            while self.peek() == Some(dash) {
                self.pos += 1;
            }
            while self.peek() == Some(' ') {
                self.pos += 1;
            }
            widths.push(self.pos - start);
        }
        (!widths.is_empty() && self.eat('\n')).then_some(widths)
    }

    /// Rows between lines of `=`. A line of dashes under a row joins the
    /// columns it runs across.
    fn simple_table(&mut self) -> Option<Table> {
        self.blank_lines();
        let start = self.pos;
        let widths = self.dashed_line('=')?;
        let ruler: String = self.c[start..self.pos].iter().collect();
        let ruler = ruler.trim_end();
        let mut indices = vec![0];
        for width in &widths {
            indices.push(indices.last()? + width);
        }
        let mut parts: Vec<Vec<SimpleRow>> = vec![Vec::new()];
        let mut next_ruler = None;
        let mut blank_before_line = false;
        while !self.at_eof() {
            if self.blank_line_at(self.pos) {
                let blank_start = self.pos;
                self.blank_lines();
                let Some(ruler_position) =
                    next_ruler.or_else(|| self.simple_table_closer(ruler, self.pos))
                else {
                    self.pos = blank_start;
                    break;
                };
                next_ruler = Some(ruler_position);
                blank_before_line = true;
                continue;
            }
            let line = self.any_line().unwrap_or_default();
            if next_ruler.is_some_and(|position| self.pos > position) {
                next_ruler = None;
            }
            let line = line.trim_end();
            if line == ruler {
                blank_before_line = false;
                if self.at_eof() || self.blank_line_at(self.pos) {
                    parts.push(Vec::new());
                    break;
                }
                if parts.len() == 2 {
                    return None;
                }
                parts.push(Vec::new());
                continue;
            }
            let rows = parts.last_mut()?;
            if line.starts_with('-')
                && line.chars().all(|ch| matches!(ch, '-' | ' '))
                && let Some(row) = rows.last_mut()
            {
                row.spans = spans_under(line, &indices);
                blank_before_line = false;
                continue;
            }
            let cells = split_line(&indices, line);
            let continues = rows.last().is_some_and(|row| row.spans.is_empty())
                && cells.first().is_some_and(|cell| cell.trim().is_empty());
            match rows.last_mut().filter(|_| continues) {
                Some(row) => {
                    if blank_before_line {
                        row.lines.push(String::new());
                    }
                    row.lines.push(line.to_owned());
                }
                None => rows.push(SimpleRow {
                    lines: vec![line.to_owned()],
                    spans: Vec::new(),
                }),
            }
            blank_before_line = false;
        }
        if parts.last().is_none_or(|part| !part.is_empty()) || parts.len() < 2 {
            return None;
        }
        parts.pop();
        let body = parts.pop().unwrap_or_default();
        let head = parts.pop().unwrap_or_default();
        if body.is_empty() && head.is_empty() {
            return None;
        }
        self.blank_lines();
        let head_count = head.len();
        let mut contents = Vec::new();
        let mut shapes = Vec::new();
        for row in head.iter().chain(&body) {
            let spans = if row.spans.is_empty() {
                vec![1; widths.len()]
            } else {
                row.spans.clone()
            };
            if !crate::table_fill::may_fill(1, spans.len()) {
                return None;
            }
            let mut starts = Vec::new();
            let mut column = 0;
            for span in &spans {
                starts.push(indices[column]);
                column += span;
            }
            starts.push(usize::MAX);
            let lines: Vec<Vec<String>> = row
                .lines
                .iter()
                .map(|line| split_line(&starts, line))
                .collect();
            for column in 0..spans.len() {
                let text: Vec<&str> = lines.iter().map(|line| line[column].as_str()).collect();
                contents.push(self.parse_blocks_text(&(text.join("\n") + "\n\n"), false));
            }
            shapes.push(spans);
        }
        simplify_cells(&mut contents);
        let mut contents = contents.into_iter();
        let mut rows: Vec<Row> = shapes
            .into_iter()
            .map(|spans| {
                let mut row = plain_row(contents.by_ref().take(spans.len()).collect());
                for (cell, span) in row.cells.iter_mut().zip(spans) {
                    cell.column_span = i64::try_from(span).unwrap_or(1);
                }
                row
            })
            .collect();
        let body_rows = rows.split_off(head_count);
        let columns = widths
            .iter()
            .map(|_| ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            })
            .collect();
        Some(make_table(columns, rows, body_rows))
    }

    /// Blank lines may separate rows in a simple table. Keep them inside only
    /// when the matching closing ruler is still ahead; otherwise leave them
    /// for the surrounding block parser.
    fn simple_table_closer(&self, ruler: &str, from: usize) -> Option<usize> {
        let mut start = from;
        while start < self.c.len() {
            let end = self.c[start..]
                .iter()
                .position(|&ch| ch == '\n')
                .map_or(self.c.len(), |offset| start + offset);
            let line: String = self.c[start..end].iter().collect();
            if line.trim_end() == ruler {
                return Some(start);
            }
            start = end.saturating_add(1);
        }
        None
    }
}

struct SimpleRow {
    lines: Vec<String>,
    /// How many columns each cell takes up, when a line of dashes says so.
    spans: Vec<usize>,
}

/// The columns that each run of dashes covers.
fn spans_under(line: &str, indices: &[usize]) -> Vec<usize> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans: Vec<usize> = Vec::new();
    for &start in &indices[..indices.len() - 1] {
        let joins = start > 0 && chars.get(start - 1) == Some(&'-');
        match spans.last_mut().filter(|_| joins) {
            Some(span) => *span += 1,
            None => spans.push(1),
        }
    }
    spans
}

fn scan_cell(
    at: &dyn Fn(usize, usize) -> Option<char>,
    top: usize,
    left: usize,
    height: usize,
    width: usize,
) -> Option<(usize, usize)> {
    if at(top, left) != Some('+') {
        return None;
    }
    for right in left + 1..width {
        match at(top, right)? {
            '+' => {
                if let Some(bottom) = scan_down(at, top, left, right, height) {
                    return Some((bottom, right));
                }
            }
            '-' | '=' => {}
            _ => return None,
        }
    }
    None
}

fn scan_down(
    at: &dyn Fn(usize, usize) -> Option<char>,
    top: usize,
    left: usize,
    right: usize,
    height: usize,
) -> Option<usize> {
    for bottom in top + 1..height {
        match at(bottom, right)? {
            '+' => {
                let bottom_ok = (left + 1..right)
                    .all(|column| matches!(at(bottom, column), Some('-' | '=' | '+')))
                    && at(bottom, left) == Some('+');
                let left_ok = (top + 1..bottom).all(|row| matches!(at(row, left), Some('|' | '+')));
                if bottom_ok && left_ok {
                    return Some(bottom);
                }
            }
            '|' => {}
            _ => return None,
        }
    }
    None
}

fn span(marks: &[usize], from: usize, to: usize) -> i64 {
    let index = |place: usize| marks.partition_point(|mark| *mark <= place);
    (index(to) - index(from)) as i64
}

/// Cells that are all a single paragraph (or empty) become `Plain`.
fn simplify_cells(cells: &mut [Vec<Block>]) {
    let simple = cells
        .iter()
        .all(|blocks| matches!(blocks.as_slice(), [] | [Block::Para(_) | Block::Plain(_)]));
    if simple {
        for blocks in cells {
            if let [Block::Para(inlines)] = blocks.as_mut_slice() {
                let inlines = std::mem::take(inlines);
                blocks[0] = Block::Plain(inlines);
            }
        }
    }
}

/// Pandoc's `simpleTableSplitLine`: split at the column starts, the last
/// column taking the rest of the line; each cell right-trimmed.
fn split_line(indices: &[usize], line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let starts = &indices[..indices.len() - 1];
    starts
        .iter()
        .enumerate()
        .map(|(index, &start)| {
            let end = starts
                .get(index + 1)
                .copied()
                .unwrap_or(chars.len())
                .min(chars.len());
            let start = start.min(end);
            chars[start..end]
                .iter()
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn plain_row(cells: Vec<Vec<Block>>) -> Row {
    Row {
        attr: Attr::empty(),
        cells: cells
            .into_iter()
            .map(|blocks| Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks,
            })
            .collect(),
    }
}

/// Short rows are filled up, so a small source can ask for a large grid.
const MAX_LIST_TABLE_CELLS: usize = 1_000_000;

/// The table of a `list-table`: its body is a list of rows, each a list of
/// cells. The first row sets the number of columns, and only one row can be
/// the head, as in Pandoc.
pub(super) fn list_table(
    title: Vec<folio_core::model::Inline>,
    body: Vec<Block>,
    widths: &str,
    head_rows: usize,
) -> Result<Block, String> {
    let only_list = |blocks: Vec<Block>| match <[Block; 1]>::try_from(blocks) {
        Ok([Block::BulletList(items)]) => items,
        _ => Vec::new(),
    };
    let rows = only_list(body).into_iter().map(only_list).collect();
    table_of_rows(title, rows, widths, head_rows)
}

/// A table with at most one head row, whose first row says how many columns it
/// has. Shorter rows are filled up.
pub(super) fn table_of_rows(
    title: Vec<folio_core::model::Inline>,
    mut rows: Vec<Vec<Vec<Block>>>,
    widths: &str,
    head_rows: usize,
) -> Result<Block, String> {
    let shares: Vec<f64> = widths
        .split(|ch: char| super::is_space(ch) || ch == ',')
        .filter(|width| !width.is_empty() && widths.trim() != "auto")
        .map(|width| width.parse().unwrap_or(0.0))
        .collect();
    let total: f64 = shares.iter().sum();
    let mut columns: Vec<ColumnSpec> = rows
        .first()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, _)| ColumnSpec {
            alignment: Alignment::Default,
            width: shares
                .get(index)
                .map(|share| share / total)
                .filter(|share| share.is_finite() && *share > 0.0),
        })
        .collect();
    if !shares.is_empty() {
        columns.truncate(shares.len());
    }
    if columns.len().saturating_mul(rows.len()) > MAX_LIST_TABLE_CELLS {
        return Err(format!(
            "a table has more than {MAX_LIST_TABLE_CELLS} cells"
        ));
    }
    let mut row = |mut cells: Vec<Vec<Block>>| {
        cells.resize(columns.len(), Vec::new());
        Row {
            attr: Attr::empty(),
            cells: cells
                .into_iter()
                .map(|blocks| Cell {
                    attr: Attr::empty(),
                    alignment: Alignment::Default,
                    row_span: 1,
                    column_span: 1,
                    blocks,
                })
                .collect(),
        }
    };
    let body_rows = rows.split_off(head_rows.min(1).min(rows.len()));
    let head: Vec<Row> = rows.into_iter().map(&mut row).collect();
    let body: Vec<Row> = body_rows.into_iter().map(&mut row).collect();
    let mut table = make_table(columns, head, body);
    if !title.is_empty() {
        table.caption.long = vec![Block::Plain(title)];
    }
    Ok(Block::Table(Box::new(table)))
}

fn make_table(columns: Vec<ColumnSpec>, head_rows: Vec<Row>, body_rows: Vec<Row>) -> Table {
    Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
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
    }
}
