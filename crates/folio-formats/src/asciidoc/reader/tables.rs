//! Tables: cells marked by a separator, or lines of separated values.

use super::attributes::Attributes;
use super::blocks::{CellContent, Surroundings};
use super::inlines::code_words;
use super::session::{Failure, Session, failure};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, Row, Table, TableBody, TableFoot,
    TableHead,
};

/// The longest cell description that is looked for before a separator.
const MAX_SPECIFICATION: usize = 24;
const MAX_COLUMNS: usize = 1000;
const MAX_CELLS: usize = 1_000_000;
/// Text of cells written once and repeated with `3*|`.
const MAX_COPIED_BYTES: usize = 16 * 1024 * 1024;

struct Source {
    text: String,
    style: Option<char>,
    alignment: Alignment,
    column_span: usize,
    row_span: usize,
    ends_row: bool,
    /// The first column the cell stands in.
    column: usize,
}

struct Column {
    alignment: Alignment,
    weight: Option<usize>,
    style: Option<char>,
}

/// A table at the start of `source`, and its length. Anything that does not
/// fill its rows is no table.
pub(super) fn table(
    source: &str,
    attributes: &Attributes,
    session: &mut Session<'_>,
    surroundings: &Surroundings,
) -> Result<Option<(Table, usize)>, Failure> {
    let Some(mark) = source.chars().next().filter(|ch| "|,:".contains(*ch)) else {
        return Ok(None);
    };
    let fence_length = |text: &str| {
        let line = text.split('\n').next().unwrap_or_default();
        line.strip_prefix(mark)
            .map(str::trim_end)
            .filter(|fence| fence.len() >= 3 && fence.chars().all(|ch| ch == '='))
            .map(|_| (line.len() + 1).min(text.len()))
    };
    let Some(content_start) = fence_length(source) else {
        return Ok(None);
    };
    // A table of marked cells also ends in the middle of a line.
    let end = source[content_start..]
        .match_indices(mark)
        .find_map(|(at, _)| {
            let at = content_start + at;
            let ends_here = mark == '|' || source[..at].ends_with('\n');
            let length = fence_length(&source[at..]).filter(|_| ends_here)?;
            Some((at, at + length))
        });
    session.charge(end.map_or(source.len(), |(_, end)| end))?;
    let Some((content_end, position)) = end else {
        return Ok(None);
    };
    let content = &source[content_start..content_end];
    let named = |name: &str| attributes.named.get(name).map(String::as_str);
    let format = match named("format") {
        Some(format @ ("csv" | "tsv" | "dsv")) => format,
        _ => match mark {
            ',' => "csv",
            ':' => "dsv",
            _ => "psv",
        },
    };
    let separator = named("separator")
        .and_then(|separator| separator.chars().next())
        .unwrap_or(match format {
            "csv" => ',',
            "tsv" => '\t',
            "dsv" => ':',
            _ => '|',
        });
    let columns = named("cols").map(columns);
    let Some(rows) = (if format == "psv" {
        let Some(mut cells) = marked_cells(content, separator) else {
            return Ok(None);
        };
        let width = match &columns {
            Some(columns) => columns.len(),
            None => {
                let first_row = cells
                    .iter()
                    .position(|cell| cell.ends_row)
                    .map_or(cells.len(), |end| end + 1);
                if let Some(last) = cells[..first_row].last_mut()
                    && last.ends_row
                    && last.text.ends_with('\n')
                {
                    last.text.pop();
                }
                cells[..first_row].iter().map(|cell| cell.column_span).sum()
            }
        };
        arrange(cells, width.min(MAX_COLUMNS))
    } else {
        separated_rows(content, separator, format == "csv")
    }) else {
        return Ok(None);
    };
    let width = columns
        .as_ref()
        .map_or_else(|| rows.first().map_or(0, |row| spanned(row)), Vec::len);
    let columns = if rows.is_empty() {
        Vec::new()
    } else {
        columns.unwrap_or_else(|| {
            (0..width)
                .map(|_| Column {
                    alignment: Alignment::Default,
                    weight: None,
                    style: None,
                })
                .collect()
        })
    };
    if rows.len().saturating_mul(columns.len()) > MAX_CELLS {
        return Err(failure(format!("a table exceeds {MAX_CELLS} cells")));
    }
    let mut lines = content
        .split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n'));
    let mut line_is_blank = || lines.next().map(|line| line.trim().is_empty());
    let implicit_header = line_is_blank() == Some(false) && line_is_blank() == Some(true);
    let options = named("options").unwrap_or_default();
    let header = options == "header" || implicit_header && options != "noheader";
    let mut rows = cell_rows(rows, &columns, session, surroundings)?;
    let head = if header && !rows.is_empty() {
        vec![rows.remove(0)]
    } else {
        Vec::new()
    };
    let foot: Vec<Row> = if options == "footer" {
        rows.pop().into_iter().collect()
    } else {
        Vec::new()
    };
    let total: usize = columns
        .iter()
        .map(|column| column.weight.unwrap_or(1))
        .sum();
    let width = columns.len();
    let table = Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns: columns
            .iter()
            .map(|column| ColumnSpec {
                alignment: column.alignment,
                width: column
                    .weight
                    .filter(|_| total > 0)
                    .map(|weight| weight as f64 / total as f64),
            })
            .collect(),
        head: TableHead {
            attr: Attr::empty(),
            rows: complete_rows(head, width),
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: complete_rows(rows, width),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: complete_rows(foot, width),
        },
    };
    Ok(Some((table, position)))
}

fn spanned(row: &[Source]) -> usize {
    row.iter().map(|cell| cell.column_span).sum()
}

/// Column descriptions such as `2*<1a`. What cannot be read ends the list.
fn columns(source: &str) -> Vec<Column> {
    let mut columns = Vec::new();
    let mut rest = source;
    loop {
        let (count, after) = number_before(rest, '*').unwrap_or((1, rest));
        let (alignment, after) = alignment(after);
        let digits = after.len()
            - after
                .trim_start_matches(|ch: char| ch.is_ascii_digit())
                .len();
        let weight = after[..digits]
            .parse::<u32>()
            .ok()
            .map(|weight| weight as usize);
        let after = &after[digits..];
        let after = after.strip_prefix(['%', '~']).unwrap_or(after);
        let (style, after) = style(after);
        for _ in 0..count.min(MAX_COLUMNS - columns.len()) {
            columns.push(Column {
                alignment,
                weight,
                style,
            });
        }
        match after.strip_prefix(',') {
            Some(after) if columns.len() < MAX_COLUMNS => rest = after.trim_start_matches(' '),
            _ => return columns,
        }
    }
}

fn number_before(source: &str, mark: char) -> Option<(usize, &str)> {
    let (digits, rest) = source.split_once(mark)?;
    let number = digits
        .parse::<u32>()
        .ok()
        .filter(|_| !digits.starts_with('+'))?;
    Some((number as usize, rest))
}

/// Horizontal and vertical alignment; the vertical one has no counterpart.
fn alignment(source: &str) -> (Alignment, &str) {
    let (alignment, rest) = match source.chars().next() {
        Some('<') => (Alignment::Left, &source[1..]),
        Some('>') => (Alignment::Right, &source[1..]),
        Some('^') => (Alignment::Center, &source[1..]),
        _ => (Alignment::Default, source),
    };
    let rest = [".<", ".>", ".^"]
        .iter()
        .find_map(|vertical| rest.strip_prefix(vertical))
        .unwrap_or(rest);
    (alignment, rest)
}

fn style(source: &str) -> (Option<char>, &str) {
    match source.chars().next() {
        Some(style @ ('a' | 'd' | 'e' | 'h' | 'l' | 'm' | 's')) => (Some(style), &source[1..]),
        _ => (None, source),
    }
}

/// `2*`, `2.3+`, alignment and style, in that order, taking up all of
/// `source`.
fn specification(source: &str) -> Option<(usize, Source)> {
    let mut cell = Source {
        text: String::new(),
        style: None,
        alignment: Alignment::Default,
        column_span: 1,
        row_span: 1,
        ends_row: false,
        column: 0,
    };
    let mut count = 1;
    let mut rest = source;
    if let Some((number, after)) = number_before(rest, '*') {
        count = number;
        rest = after;
    }
    if let Some((spans, after)) = rest.split_once('+') {
        let (columns, rows) = spans.split_once('.').unwrap_or((spans, "1"));
        let read = |digits: &str| {
            digits
                .parse::<u32>()
                .ok()
                .filter(|number| *number > 0)
                .map(|number| number as usize)
        };
        cell.column_span = if columns.is_empty() && !spans.is_empty() {
            1
        } else {
            read(columns)?
        };
        cell.row_span = read(rows)?;
        rest = after;
    }
    let (alignment, after) = alignment(rest);
    let (style, after) = style(after);
    cell.alignment = alignment;
    cell.style = style;
    after.is_empty().then_some((count, cell))
}

fn marked_cells(content: &str, separator: char) -> Option<Vec<Source>> {
    let mut rest = content;
    loop {
        let line = rest.split('\n').next().unwrap_or_default();
        if rest.is_empty() || !line.trim().is_empty() && !line.starts_with("// ") {
            break;
        }
        rest = rest.get(line.len() + 1..).unwrap_or_default();
    }
    if rest.is_empty() {
        return Some(Vec::new());
    }
    let first = rest.find(separator)?;
    let (mut count, mut open) = specification(rest[..first].trim_start())?;
    rest = &rest[first + separator.len_utf8()..];
    let mut cells: Vec<Source> = Vec::new();
    let mut copied = 0_usize;
    loop {
        let mut text = String::new();
        let mut next = None;
        loop {
            let Some(end) = rest.find(separator) else {
                text.push_str(rest);
                break;
            };
            let before = &rest[..end];
            let after = &rest[end + separator.len_utf8()..];
            if let Some(before) = before.strip_suffix('\\') {
                text.push_str(before);
                text.push(separator);
                rest = after;
                continue;
            }
            let from = before.len().saturating_sub(MAX_SPECIFICATION);
            let (start, found) = (from..=before.len())
                .filter(|start| before.is_char_boundary(*start))
                .find_map(|start| Some((start, specification(&before[start..])?)))?;
            text.push_str(&before[..start]);
            next = Some(found);
            rest = after;
            break;
        }
        open.ends_row = next.is_some() && text.trim_end_matches([' ', '\t']).ends_with('\n');
        if next.is_some() {
            text.truncate(text.trim_end_matches(' ').len());
        }
        open.text = text;
        copied = copied.saturating_add(count.saturating_mul(open.text.len() + 1));
        if copied > MAX_COPIED_BYTES || cells.len().saturating_add(count) > MAX_CELLS {
            return None;
        }
        for index in 0..count {
            cells.push(Source {
                text: open.text.clone(),
                ends_row: open.ends_row && index + 1 == count,
                ..open
            });
        }
        match next {
            Some((following, cell)) => (count, open) = (following, cell),
            None => return Some(cells),
        }
    }
}

/// Fill rows of `width` columns, leaving out the ones that cells above
/// reach into.
fn arrange(cells: Vec<Source>, width: usize) -> Option<Vec<Vec<Source>>> {
    let mut rows = Vec::new();
    let mut reach = vec![0_usize; width];
    let mut cells = cells.into_iter().peekable();
    if width == 0 {
        return cells.peek().is_none().then_some(rows);
    }
    while cells.peek().is_some() {
        let mut row = Vec::new();
        let mut column = 0;
        while column < width {
            if reach[column] > 0 {
                reach[column] -= 1;
                column += 1;
                continue;
            }
            let mut cell = cells.next()?;
            let free = reach[column..]
                .iter()
                .take(cell.column_span)
                .take_while(|rows| **rows == 0)
                .count();
            cell.column = column;
            cell.column_span = free;
            reach[column..column + cell.column_span].fill(cell.row_span - 1);
            column += cell.column_span;
            row.push(cell);
        }
        rows.push(row);
        if rows.len().saturating_mul(width) > MAX_CELLS {
            return None;
        }
    }
    Some(rows)
}

/// Lines of values. Quoted values may hold separators and line endings.
fn separated_rows(content: &str, separator: char, quotes: bool) -> Option<Vec<Vec<Source>>> {
    let mut rows = Vec::new();
    let mut rest = content.trim_start_matches(['\n', ' ']);
    while !rest.is_empty() {
        let mut row = Vec::new();
        loop {
            let value = rest.trim_start_matches(' ');
            let mut text = String::new();
            if let Some(quoted) = value.strip_prefix('"').filter(|_| quotes) {
                let (value, after) = quoted.split_once('"')?;
                text.push_str(value);
                rest = after;
            } else {
                let mut chars = rest.char_indices().peekable();
                let mut end = rest.len();
                while let Some((index, ch)) = chars.next() {
                    if !quotes
                        && ch == '\\'
                        && chars.peek().is_some_and(|(_, next)| *next == separator)
                    {
                        chars.next();
                        text.push(separator);
                    } else if ch == separator || ch == '\n' {
                        end = index;
                        break;
                    } else {
                        text.push(ch);
                    }
                }
                rest = &rest[end..];
            }
            row.push(Source {
                text,
                style: None,
                alignment: Alignment::Default,
                column_span: 1,
                row_span: 1,
                ends_row: false,
                column: row.len(),
            });
            if let Some(after) = rest.strip_prefix(separator) {
                rest = after;
            } else if rest.is_empty() || rest.starts_with('\n') {
                break;
            } else {
                return None;
            }
        }
        rows.push(row);
        rest = rest.trim_start_matches('\n');
    }
    Some(rows)
}

fn cell_rows(
    rows: Vec<Vec<Source>>,
    columns: &[Column],
    session: &mut Session<'_>,
    surroundings: &Surroundings,
) -> Result<Vec<Row>, Failure> {
    let mut output = Vec::new();
    for row in rows {
        let mut cells = Vec::new();
        for source in row {
            let style = source
                .style
                .or_else(|| columns.get(source.column).and_then(|column| column.style));
            cells.push(Cell {
                attr: Attr::empty(),
                alignment: source.alignment,
                row_span: i64::try_from(source.row_span).unwrap_or(1),
                column_span: i64::try_from(source.column_span).unwrap_or(1),
                blocks: cell_content(&source.text, style, session, surroundings)?,
            });
        }
        output.push(Row {
            attr: Attr::empty(),
            cells,
        });
    }
    let is_simple = |cell: &Cell| matches!(cell.blocks.as_slice(), [] | [Block::Para(_)]);
    if output.iter().all(|row| row.cells.iter().all(is_simple)) {
        for cell in output.iter_mut().flat_map(|row| row.cells.iter_mut()) {
            for block in &mut cell.blocks {
                if let Block::Para(inlines) = block {
                    *block = Block::Plain(std::mem::take(inlines));
                }
            }
        }
    }
    Ok(output)
}

fn cell_content(
    text: &str,
    style: Option<char>,
    session: &mut Session<'_>,
    surroundings: &Surroundings,
) -> Result<Vec<Block>, Failure> {
    match style {
        Some('a') => return surroundings.cell_blocks(text.trim_start(), CellContent::Any, session),
        Some('l') => return Ok(vec![Block::CodeBlock(Attr::empty(), text.to_owned())]),
        _ => {}
    }
    let mut blocks = surroundings.cell_blocks(
        text.trim_start_matches(' '),
        match style {
            Some('e' | 'h' | 'm' | 's') => CellContent::Styled,
            _ => CellContent::Paragraphs,
        },
        session,
    )?;
    for block in &mut blocks {
        let paragraph = match block {
            Block::Div(_, contents) => contents.last_mut(),
            block => Some(block),
        };
        let Some(Block::Para(inlines)) = paragraph else {
            continue;
        };
        let content = std::mem::take(inlines);
        *inlines = match style {
            Some('e') => vec![Inline::Emph(content)],
            Some('s') => vec![Inline::Strong(content)],
            Some('m') => code_words(content),
            _ => content,
        };
    }
    Ok(blocks)
}

/// Keep cells within their part of the table and fill short rows.
fn complete_rows(mut rows: Vec<Row>, width: usize) -> Vec<Row> {
    let count = rows.len();
    let mut reach = vec![0_usize; width];
    for (index, row) in rows.iter_mut().enumerate() {
        let mut column = 0;
        let mut cells = Vec::new();
        let mut given = std::mem::take(&mut row.cells).into_iter();
        while column < width {
            if reach[column] > 0 {
                reach[column] -= 1;
                column += 1;
                continue;
            }
            let mut cell = given.next().unwrap_or_else(|| Cell {
                attr: Attr::empty(),
                alignment: Alignment::Default,
                row_span: 1,
                column_span: 1,
                blocks: Vec::new(),
            });
            let wanted = usize::try_from(cell.column_span).unwrap_or(1).max(1);
            let columns = reach[column..]
                .iter()
                .take(wanted)
                .take_while(|reached| **reached == 0)
                .count();
            let rows = usize::try_from(cell.row_span)
                .unwrap_or(1)
                .clamp(1, count - index);
            reach[column..column + columns].fill(rows - 1);
            column += columns;
            cell.column_span = i64::try_from(columns).unwrap_or(1);
            cell.row_span = i64::try_from(rows).unwrap_or(1);
            cells.push(cell);
        }
        row.cells = cells;
    }
    rows
}
