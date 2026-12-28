//! Haddock grid tables (haddock-library 1.11's `table`).
//!
//! The first `+---+` line fixes the table width; following lines that start
//! and end with `|` or `+` belong to the table. The first all-`+`/`=` line
//! separates header rows. Cells are found by walking borders clockwise from
//! each corner. Like the reference, a row shorter than a border it must
//! cross is an error rather than a cell boundary.
use super::inline;
use super::markup::{Doc, GridTable};
use super::{Failure, is_horizontal_space, is_space};
use std::collections::BTreeSet;

/// A cell: top row, left column, bottom row, right column (border positions).
#[derive(Clone, Copy)]
struct Cell {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

/// Parse a table at `pos`; on `Ok(None)` the position is unspecified.
pub(super) fn parse(s: &[char], pos: &mut usize) -> Result<Option<Doc>, Failure> {
    let Some(first) = first_row(s, pos) else {
        return Ok(None);
    };
    let width = first.len();
    let mut rows = vec![first];
    while let Some(row) = rest_row(s, pos, width) {
        rows.push(row);
    }
    let header = rows
        .iter()
        .position(|row| row.iter().all(|ch| matches!(ch, '+' | '=')));
    if let Some(index) = header {
        for ch in &mut rows[index] {
            if *ch == '=' {
                *ch = '-';
            }
        }
    }
    let cells = find_cells(&rows, width)?;
    Ok(Some(Doc::Table(build(&rows, header, &cells))))
}

fn skip_horizontal_space(s: &[char], pos: &mut usize) {
    while s.get(*pos).copied().is_some_and(is_horizontal_space) {
        *pos += 1;
    }
}

fn first_row(s: &[char], pos: &mut usize) -> Option<Vec<char>> {
    skip_horizontal_space(s, pos);
    let start = *pos;
    while matches!(s.get(*pos), Some('-' | '+')) {
        *pos += 1;
    }
    let row = s[start..*pos].to_vec();
    if row.len() < 2 || row.first() != Some(&'+') || row.last() != Some(&'+') {
        return None;
    }
    skip_horizontal_space(s, pos);
    if s.get(*pos) != Some(&'\n') {
        return None;
    }
    *pos += 1;
    Some(row)
}

fn rest_row(s: &[char], pos: &mut usize, width: usize) -> Option<Vec<char>> {
    let save = *pos;
    let mut at = *pos;
    skip_horizontal_space(s, &mut at);
    let start = at;
    while at - start < width && s.get(at).is_some_and(|ch| *ch != '\n') {
        at += 1;
    }
    let row = s[start..at].to_vec();
    let edge = |ch: Option<&char>| matches!(ch, Some('|' | '+'));
    if row.len() < 2 || !edge(row.first()) || !edge(row.last()) {
        *pos = save;
        return None;
    }
    skip_horizontal_space(s, &mut at);
    if s.get(at) != Some(&'\n') {
        *pos = save;
        return None;
    }
    *pos = at + 1;
    Some(row)
}

/// `T.index`, which fails on a short row.
fn index(rows: &[Vec<char>], y: usize, x: usize) -> Result<char, Failure> {
    rows[y].get(x).copied().ok_or(Failure::TableIndex)
}

fn find_cells(rows: &[Vec<char>], width: usize) -> Result<Vec<Cell>, Failure> {
    let height = rows.len();
    let mut queue = BTreeSet::from([(0usize, 0usize)]);
    let mut cells = Vec::new();
    while let Some((y, x)) = queue.pop_first() {
        if y + 1 >= height || x + 1 >= width {
            continue;
        }
        if let Some((right, bottom)) = scan_right(rows, width, x, y)? {
            cells.push(Cell {
                top: y,
                left: x,
                bottom,
                right,
            });
            queue.extend([(y, right), (bottom, x), (bottom, right)]);
        }
    }
    Ok(cells)
}

fn scan_right(
    rows: &[Vec<char>],
    width: usize,
    x: usize,
    y: usize,
) -> Result<Option<(usize, usize)>, Failure> {
    for right in x + 1..width {
        match index(rows, y, right)? {
            '+' => {
                if let Some(found) = scan_down(rows, x, y, right)? {
                    return Ok(Some(found));
                }
            }
            '-' => {}
            _ => return Ok(None),
        }
    }
    Ok(None)
}

fn scan_down(
    rows: &[Vec<char>],
    x: usize,
    y: usize,
    right: usize,
) -> Result<Option<(usize, usize)>, Failure> {
    for bottom in y + 1..rows.len() {
        match index(rows, bottom, right)? {
            '+' => {
                if scan_left(rows, x, y, right, bottom)? {
                    return Ok(Some((right, bottom)));
                }
            }
            '|' => {}
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// Bottom border from `x` to `right`, then the left border back up.
fn scan_left(
    rows: &[Vec<char>],
    x: usize,
    y: usize,
    right: usize,
    bottom: usize,
) -> Result<bool, Failure> {
    for column in x..=right {
        if !matches!(index(rows, bottom, column)?, '+' | '-') {
            return Ok(false);
        }
    }
    for row in y..=bottom {
        if !matches!(index(rows, row, x)?, '+' | '|') {
            return Ok(false);
        }
    }
    Ok(true)
}

fn build(rows: &[Vec<char>], header: Option<usize>, cells: &[Cell]) -> GridTable {
    let stops: BTreeSet<usize> = cells
        .iter()
        .flat_map(|cell| [cell.top, cell.bottom])
        .collect();
    let stops: Vec<usize> = stops.into_iter().collect();
    let row_tops = &stops[..stops.len().saturating_sub(1)];
    let mut table_rows: Vec<Vec<Doc>> = row_tops
        .iter()
        .map(|top| {
            // `find_cells` lists the cells from top to bottom.
            let first = cells.partition_point(|cell| cell.top < *top);
            cells[first..]
                .iter()
                .take_while(|cell| cell.top == *top)
                .map(|cell| inline::parse_paragraph(&extract(rows, cell)))
                .collect()
        })
        .collect();
    let split = header.and_then(|index| stops.iter().position(|stop| *stop == index));
    match split {
        Some(split) => {
            let body_rows = table_rows.split_off(split.min(table_rows.len()));
            GridTable {
                header_rows: table_rows,
                body_rows,
            }
        }
        None => GridTable {
            header_rows: Vec::new(),
            body_rows: table_rows,
        },
    }
}

/// Cell text inside the borders, each line stripped, joined by newlines.
fn extract(rows: &[Vec<char>], cell: &Cell) -> Vec<char> {
    let left = cell.left + 1;
    let length = cell.right.saturating_sub(cell.left + 1);
    let mut out = Vec::new();
    for (index, row) in rows[cell.top + 1..cell.bottom].iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let start = left.min(row.len());
        let end = (left + length).min(row.len());
        let segment = &row[start..end];
        let lead = segment.iter().take_while(|ch| is_space(**ch)).count();
        let trail = segment[lead..]
            .iter()
            .rev()
            .take_while(|ch| is_space(**ch))
            .count();
        out.extend_from_slice(&segment[lead..segment.len() - trail]);
    }
    out
}
