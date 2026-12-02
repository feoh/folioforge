//! Grid tables (with row and column spans) and simple tables.
use super::Parser;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Row, Table, TableBody, TableFoot, TableHead,
};

/// Pandoc's default `--columns`, used for grid-table column widths.
const COLUMNS: usize = 72;

struct GridCell {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

impl Parser<'_> {
    pub(super) fn table(&mut self) -> Option<Vec<Block>> {
        let start = self.pos;
        if let Some(table) = self.grid_table() {
            return Some(vec![Block::Table(Box::new(table))]);
        }
        self.pos = start;
        if let Some(table) = self.simple_table(false) {
            return Some(vec![Block::Table(Box::new(table))]);
        }
        self.pos = start;
        self.simple_table(true)
            .map(|table| vec![Block::Table(Box::new(table))])
    }

    fn grid_table(&mut self) -> Option<Table> {
        if self.peek() != Some('+') {
            return None;
        }
        let mut lines: Vec<Vec<char>> = Vec::new();
        while matches!(self.peek(), Some('+' | '|')) {
            let line = self.any_line().unwrap_or_default();
            lines.push(line.trim_end_matches([' ', '\t']).chars().collect());
        }
        let is_border = |line: &[char]| {
            line.first() == Some(&'+') && line.iter().all(|ch| matches!(ch, '+' | '-' | '='))
        };
        if lines.len() < 2 || !is_border(&lines[0]) || !is_border(lines.last()?) {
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
        let head_line = (1..lines.len() - 1)
            .find(|&row| lines[row].first() == Some(&'+') && lines[row].contains(&'='));
        cells.sort_by_key(|cell| (cell.top, cell.left));
        let mut contents = Vec::new();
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
            let indent = text_lines
                .iter()
                .filter(|line| !line.trim().is_empty())
                .map(|line| line.len() - line.trim_start_matches(' ').len())
                .min()
                .unwrap_or(0);
            for line in &mut text_lines {
                *line = line.chars().skip(indent).collect();
            }
            let text = text_lines.join("\n") + "\n\n";
            contents.push(self.parse_blocks_text(&text, false));
        }
        simplify_cells(&mut contents);
        let mut head_rows = Vec::new();
        let mut body_rows = Vec::new();
        for (row_index, &row_line) in row_lines.iter().enumerate() {
            let row_cells: Vec<Cell> = cells
                .iter()
                .zip(contents.iter())
                .filter(|(cell, _)| cell.top == row_line)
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
            } else {
                body_rows.push(row);
            }
        }
        let total = column_marks.last()? - column_marks.first()?;
        let divisor = total.max(COLUMNS) as f64;
        let columns = column_marks
            .windows(2)
            .map(|pair| ColumnSpec {
                alignment: Alignment::Default,
                width: Some((pair[1] - pair[0]) as f64 / divisor),
            })
            .collect();
        self.blank_lines();
        Some(make_table(columns, head_rows, body_rows))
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

    fn simple_table(&mut self, headless: bool) -> Option<Table> {
        self.blank_lines();
        let raw_head = if headless {
            None
        } else {
            self.dashed_line('=')?;
            Some(self.any_line().unwrap_or_default())
        };
        let start = self.pos;
        let widths = match self.dashed_line('=') {
            Some(widths) => widths,
            None if !headless => {
                self.pos = start;
                self.dashed_line('-')?
            }
            None => return None,
        };
        let mut indices = vec![0];
        for width in &widths {
            indices.push(indices.last().unwrap() + width);
        }
        let mut heads = Vec::new();
        if let Some(raw_head) = &raw_head {
            for text in split_line(&indices, raw_head) {
                heads.push(self.plain_cell(text.trim()));
            }
        }
        let mut rows: Vec<Vec<Vec<Block>>> = Vec::new();
        loop {
            let save = self.pos;
            if self.dashed_line('=').is_some() {
                break;
            }
            self.pos = save;
            if self.at_eof() || self.blank_line_at(self.pos) {
                return None;
            }
            let first = split_line(&indices, &self.any_line().unwrap_or_default());
            let mut continuation = Vec::new();
            loop {
                let save = self.pos;
                if self.at_eof() || self.blank_line_at(self.pos) || self.dashed_line('=').is_some()
                {
                    self.pos = save;
                    break;
                }
                self.pos = save;
                let line = split_line(&indices, &self.any_line().unwrap_or_default());
                if line
                    .iter()
                    .any(|cell| cell.chars().all(|ch| ch == ' ' || ch == '\t'))
                {
                    continuation.push(line);
                } else {
                    self.pos = save;
                    break;
                }
            }
            let mut cells = Vec::new();
            for column in 0..widths.len() {
                let mut text: Vec<&str> = std::iter::once(&first)
                    .chain(continuation.iter())
                    .map(|line| line[column].as_str())
                    .collect();
                if !continuation.is_empty() {
                    text.push("");
                }
                let mut text = text.join("\n");
                text.push('\n');
                cells.push(self.parse_blocks_text(&text, false));
            }
            rows.push(cells);
            let save = self.pos;
            if self.dashed_line('-').is_none() {
                self.pos = save;
            }
        }
        if rows.is_empty() {
            return None;
        }
        self.blank_lines();
        let mut all: Vec<Vec<Block>> = rows.iter().flatten().cloned().collect();
        simplify_cells(&mut all);
        let mut all = all.into_iter();
        let body_rows = rows
            .iter()
            .map(|row| plain_row(row.iter().map(|_| all.next().unwrap_or_default()).collect()))
            .collect();
        let head_rows = if heads.iter().all(Vec::is_empty) {
            Vec::new()
        } else {
            vec![plain_row(heads)]
        };
        let columns = widths
            .iter()
            .map(|_| ColumnSpec {
                alignment: Alignment::Default,
                width: None,
            })
            .collect();
        Some(make_table(columns, head_rows, body_rows))
    }

    /// Header cells: `many plain` over the trimmed text.
    fn plain_cell(&mut self, text: &str) -> Vec<Block> {
        let inlines = self.parse_inline_text(text);
        if inlines.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(inlines)]
        }
    }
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
    marks
        .iter()
        .filter(|&&mark| mark > from && mark <= to)
        .count() as i64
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
