//! Pipe, simple, multiline and grid tables with captions.
use super::attributes::attributes;
use super::metadata::plain_cell;
use super::scan;
use super::{Origin, Parser, sequence};
use crate::table_fill::{may_fill, row_width};
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Inline, Row, Table, TableBody, TableFoot,
    TableHead,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MAX_COLUMNS: usize = 4096;

/// Dashes of one column: start offset, dash count and distance to the next.
struct Dashes {
    start: usize,
    length: usize,
    full: usize,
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

fn row(cells: Vec<Cell>) -> Row {
    Row {
        attr: Attr::empty(),
        cells,
    }
}

fn simple_row(columns: usize, cells: Vec<Vec<Block>>) -> Row {
    let mut cells: Vec<Cell> = cells.into_iter().take(columns).map(cell).collect();
    let filled = row_width(cells.len(), columns);
    cells.resize_with(filled, || cell(Vec::new()));
    row(cells)
}

fn table(columns: Vec<ColumnSpec>, head: Vec<Row>, body: Vec<Row>, foot: Vec<Row>) -> Table {
    Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: Vec::new(),
        },
        columns,
        head: TableHead {
            attr: Attr::empty(),
            rows: head,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: body,
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: foot,
        },
    }
}

/// Alignment implied by where a heading sits above its dashes.
fn heading_alignment(lines: &[String], length: usize) -> Alignment {
    let Some(shortest) = lines
        .iter()
        .map(|line| line.trim_end_matches(scan::BLANK))
        .filter(|line| !line.is_empty())
        .min_by_key(|line| line.chars().count())
    else {
        return Alignment::Default;
    };
    let left = shortest.starts_with([' ', '\t']);
    let right = shortest.chars().count() < length;
    match (left, right) {
        (true, false) => Alignment::Right,
        (false, true) => Alignment::Left,
        (true, true) => Alignment::Center,
        (false, false) => Alignment::Default,
    }
}

/// Parse `--- ---` column dashes after at most three spaces.
fn dashed_line(line: &str, tab_stop: usize) -> Option<Vec<Dashes>> {
    let indent = scan::spaces(line);
    let mut at = indent;
    if indent >= tab_stop || !line[at..].starts_with('-') {
        return None;
    }
    let mut columns = Vec::new();
    while at < line.len() {
        let length = scan::run(&line[at..], '-');
        if length == 0 || columns.len() == MAX_COLUMNS {
            return None;
        }
        let after = &line[at + length..];
        let gap = after.len() - after.trim_start_matches([' ', '\t']).len();
        columns.push(Dashes {
            start: at,
            length,
            full: length + gap,
        });
        at += length + gap;
    }
    Some(columns)
}

/// Cut a line at the columns' starting offsets, counted in characters. As in
/// Pandoc, a tab has no width.
fn split_line(line: &str, columns: &[Dashes]) -> Vec<String> {
    let mut cells = vec![String::new(); columns.len()];
    let mut width = 0;
    let mut index = 0;
    for ch in line.chars() {
        if ch != '\t' {
            while columns
                .get(index + 1)
                .is_some_and(|next| next.start <= width)
            {
                index += 1;
            }
            width += 1;
        }
        if columns
            .get(index)
            .is_some_and(|column| column.start < width.max(1))
        {
            cells[index].push(ch);
        }
    }
    cells
}

/// Relative widths of dashed columns against the reader's text width.
fn dashed_widths(columns: &[Dashes], text_width: usize) -> Vec<f64> {
    let mut lengths: Vec<usize> = columns.iter().map(|column| column.full).collect();
    if let Some(last) = lengths.last_mut() {
        *last += 1;
    }
    if let [.., previous, last] = lengths.as_mut_slice()
        && *last < *previous
        && *previous - *last <= 2
    {
        *last = *previous;
    }
    let total = lengths.iter().sum::<usize>() + columns.first().map_or(0, |column| column.start);
    let quotient = total.max(text_width) as f64;
    lengths
        .iter()
        .map(|length| *length as f64 / quotient)
        .collect()
}

fn specs(alignments: Vec<Alignment>, widths: Vec<Option<f64>>) -> Vec<ColumnSpec> {
    alignments
        .into_iter()
        .zip(widths)
        .map(|(alignment, width)| ColumnSpec { alignment, width })
        .collect()
}

impl Parser<'_> {
    /// Cheap test whether a captioned table starts at `at`.
    pub(super) fn is_table_at(&self, at: usize) -> bool {
        let next = self.skip_blank_lines({
            let mut end = self.next_line(at);
            while end < self.source.text.len() && !self.blank_at(end) {
                end = self.next_line(end);
            }
            end
        });
        next < self.source.text.len() && self.table_shape(next)
    }

    fn table_shape(&self, at: usize) -> bool {
        let line = &self.source.text[at..self.line_end(at)];
        let next = self.next_line(at);
        let following = &self.source.text[next..self.line_end(next)];
        (self.ext.pipe_tables && pipe_break(following).is_some())
            || (self.ext.grid_tables && is_grid_border(line.trim_matches(scan::BLANK)))
            || ((self.ext.simple_tables || self.ext.multiline_tables)
                && (dashed_line(line.trim_end_matches(scan::BLANK), self.options.tab_stop)
                    .is_some()
                    || dashed_line(
                        following.trim_end_matches(scan::BLANK),
                        self.options.tab_stop,
                    )
                    .is_some()))
    }

    pub(super) fn table(&mut self, out: &mut Vec<Block>) -> bool {
        let start = self.checkpoint();
        let before = self.table_caption();
        let Some(mut table) = self.table_body() else {
            self.restore(start);
            return false;
        };
        self.source.pos = self.skip_blank_lines(self.source.pos);
        let caption = before.or_else(|| self.table_caption());
        if let Some((inlines, attr)) = caption {
            table.attr = attr;
            if !inlines.is_empty() {
                table.caption.long = vec![Block::Plain(inlines)];
            }
        }
        out.push(Block::Table(Box::new(table)));
        true
    }

    fn table_body(&mut self) -> Option<Table> {
        let start = self.source.pos;
        if self.at_end() || self.blank_at(start) {
            return None;
        }
        // Its first row can go on after the line, so its shape shows only then.
        if self.ext.pipe_tables
            && let Some(table) = self.pipe_table()
        {
            return Some(table);
        }
        if !self.table_shape_near(start) {
            return None;
        }
        let table = self.drawn_table();
        table.filter(|_| self.source.text[..self.source.pos].ends_with('\n'))
    }

    /// A table whose columns lines of dashes mark.
    fn drawn_table(&mut self) -> Option<Table> {
        if self.ext.multiline_tables
            && let Some(table) = self.multiline_table(false)
        {
            return Some(table);
        }
        if self.ext.simple_tables
            && let Some(table) = self.simple_table(true).or_else(|| self.simple_table(false))
        {
            return Some(table);
        }
        if self.ext.multiline_tables
            && let Some(table) = self.multiline_table(true)
        {
            return Some(table);
        }
        if self.ext.grid_tables {
            return self.grid_table();
        }
        None
    }

    fn table_shape_near(&self, at: usize) -> bool {
        self.table_shape(at)
            || self.source.text[at..]
                .trim_start_matches(' ')
                .starts_with("--")
    }

    fn table_caption(&mut self) -> Option<(Vec<Inline>, Attr)> {
        if !self.ext.table_captions || self.at_end() {
            return None;
        }
        let start = self.source.pos;
        let text = self.text();
        let indent = scan::spaces(&text[start..]);
        if indent >= self.options.tab_stop {
            return None;
        }
        let rest = &text[start + indent..];
        let marker = if rest.starts_with("Table:") || rest.starts_with("table:") {
            6
        } else if rest.starts_with(':')
            && !rest[1..].starts_with(|ch: char| ch.is_ascii_punctuation())
        {
            1
        } else {
            return None;
        };
        self.source.pos = start + indent + marker;
        self.source.pos += scan::spaces(self.rest());
        let mut inlines = Vec::new();
        let mut attr = Attr::empty();
        loop {
            if self.ext.table_attributes
                && self.rest().starts_with('{')
                && let Some((parsed, length)) =
                    attributes(self.rest(), self.ext.all_symbols_escapable)
                && self.blank_at(self.source.pos + length)
                && self.blank_at(self.next_line(self.source.pos + length))
            {
                attr = parsed;
                self.source.pos += length;
                break;
            }
            if !self.inline(&mut inlines) {
                break;
            }
        }
        if !self.at_end() && !self.blank_at(self.source.pos) {
            self.source.pos = start;
            return None;
        }
        self.source.pos = self.skip_blank_lines(self.source.pos);
        Some((sequence::trim(inlines), attr))
    }

    fn plain_blocks(&mut self, text: &str) -> Vec<Block> {
        if text.trim_matches(scan::BLANK).is_empty() {
            return Vec::new();
        }
        self.nested(
            text.trim_matches(scan::BLANK).to_owned(),
            Origin::Unknown,
            |parser| {
                let mut blocks = Vec::new();
                loop {
                    let mut inlines = Vec::new();
                    while parser.inline(&mut inlines) {}
                    if inlines.is_empty() {
                        return blocks;
                    }
                    blocks.push(Block::Plain(sequence::trim(inlines)));
                }
            },
        )
    }

    // Pipe tables

    fn pipe_table(&mut self) -> Option<Table> {
        let start = self.source.pos;
        let text = self.text();
        if scan::spaces(&text[start..]) >= self.options.tab_stop {
            return None;
        }
        let (head, separator) = self.pipe_cells(start)?;
        let columns = pipe_break(&text[separator..self.line_end(separator)])
            .filter(|_| self.is_ended(separator))?;
        let count = columns.len();
        let mut at = self.next_line(separator);
        let mut rows = Vec::new();
        while self.is_ended(at)
            && !self.blank_at(at)
            && let Some((cells, end)) = self.pipe_cells(at)
        {
            rows.push(cells);
            at = end;
        }
        self.source.pos = at;
        // A row counts with a bar on each side of every cell, whether it has
        // them or not, and without the cells that the table has no column for.
        let longest = std::iter::once(&head)
            .chain(&rows)
            .map(|cells| {
                let cells = &cells[..cells.len().min(count)];
                cells.iter().map(|cell| cell.width() + 1).sum::<usize>() + 1
            })
            .max()
            .unwrap_or(0);
        let convert = |parser: &mut Self, cells: Vec<String>| {
            let cells = cells
                .into_iter()
                .take(count)
                .map(|text| parser.pipe_cell(text.trim_matches(scan::BLANK).to_owned()))
                .collect();
            simple_row(count, cells)
        };
        let head = convert(self, head);
        let rows = rows
            .into_iter()
            .map(|cells| convert(self, cells))
            .collect::<Vec<_>>();
        let total: usize = columns.iter().map(|(_, length)| length).sum();
        let columns = columns
            .into_iter()
            .map(|(alignment, length)| ColumnSpec {
                alignment,
                width: (longest > self.options.columns).then(|| length as f64 / total as f64),
            })
            .collect();
        let head = if head.cells.iter().all(|cell| cell.blocks.is_empty()) {
            Vec::new()
        } else {
            vec![head]
        };
        Some(table(columns, head, rows, Vec::new()))
    }

    fn pipe_cell(&mut self, text: String) -> Vec<Block> {
        let (inlines, complete) = self.nested(text, Origin::Unknown, |parser| {
            let inlines = parser.all_inlines();
            (inlines, parser.at_end())
        });
        let inlines = if complete {
            sequence::trim(inlines)
        } else {
            inlines
        };
        if inlines.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(inlines)]
        }
    }

    /// Split a row at the bars that no inline construct protects; code or math
    /// may carry a row over a line end. Returns the cells with the space around
    /// them, and the start of the next line.
    fn pipe_cells(&mut self, start: usize) -> Option<(Vec<String>, usize)> {
        let text = self.text();
        let mut end = self.line_end(start);
        if !text[start..end].contains('|') {
            return None;
        }
        let mut at = start + scan::spaces(&text[start..]);
        let open = text[at..].starts_with('|');
        at += usize::from(open);
        let mut has_bar = open;
        let mut cells = Vec::new();
        let mut cell = at;
        while at < end {
            if text[at..].starts_with('|') {
                cells.push(text[cell..at].to_owned());
                has_bar = true;
                at += 1;
                cell = at;
            } else {
                at += self
                    .opaque_length(at)
                    .unwrap_or_else(|| text[at..].chars().next().map_or(1, char::len_utf8));
                if at > end {
                    end = self.line_end(at);
                }
            }
        }
        // Space after the last bar is a cell, too, if the table has room for it.
        if cell < end {
            cells.push(text[cell..end].to_owned());
        }
        has_bar.then(|| (cells, (end + 1).min(text.len())))
    }

    // Simple and multiline tables

    fn dashes_at(&self, at: usize) -> Option<Vec<Dashes>> {
        dashed_line(
            self.source.text[at..self.line_end(at)].trim_end_matches(scan::BLANK),
            self.options.tab_stop,
        )
    }

    /// A line consisting only of dashes, or of dashed columns.
    fn is_table_footer(&self, at: usize) -> bool {
        at < self.source.text.len() && self.dashes_at(at).is_some()
    }

    fn simple_table(&mut self, headed: bool) -> Option<Table> {
        let start = self.source.pos;
        let text = self.text();
        let dashes = if headed { self.next_line(start) } else { start };
        let columns = self.dashes_at(dashes)?;
        let mut at = self.next_line(dashes);
        let sample = if headed { start } else { at };
        if headed && self.blank_at(start) || (!headed && self.blank_at(at)) {
            return None;
        }
        let head_cells = split_line(&text[sample..self.line_end(sample)], &columns);
        let alignments = head_cells
            .iter()
            .zip(&columns)
            .map(|(cell, column)| heading_alignment(std::slice::from_ref(cell), column.length))
            .collect();
        let mut lines = Vec::new();
        loop {
            if at >= text.len() || self.blank_at(at) {
                if !headed {
                    return None;
                }
                break;
            }
            if self.is_table_footer(at) {
                at = self.next_line(at);
                break;
            }
            // A short line still has a cell under each run of dashes.
            if !may_fill(1, columns.len()) {
                return None;
            }
            lines.push(split_line(&text[at..self.line_end(at)], &columns));
            at = self.next_line(at);
        }
        if lines.is_empty() {
            return None;
        }
        let count = columns.len();
        self.source.pos = at;
        let mut convert = |cells: Vec<String>| {
            let cells = cells.iter().map(|cell| self.plain_blocks(cell)).collect();
            simple_row(count, cells)
        };
        let head = if headed {
            vec![convert(head_cells)]
        } else {
            Vec::new()
        };
        let rows = lines.into_iter().map(convert).collect();
        Some(table(
            specs(alignments, vec![None; count]),
            head,
            rows,
            Vec::new(),
        ))
    }

    fn is_full_rule(&self, at: usize) -> bool {
        let line = self.source.text[at..self.line_end(at)].trim_end_matches(scan::BLANK);
        let indent = scan::spaces(line);
        indent < self.options.tab_stop
            && line.len() > indent
            && line[indent..].bytes().all(|byte| byte == b'-')
    }

    fn multiline_table(&mut self, headless: bool) -> Option<Table> {
        let start = self.source.pos;
        let text = self.text();
        let mut at = start;
        let mut head_lines = Vec::new();
        if !headless {
            if !self.is_full_rule(at) && self.dashes_at(at).is_none() {
                return None;
            }
            at = self.next_line(at);
            if self.blank_at(at) {
                return None;
            }
            while at < text.len() && self.dashes_at(at).is_none() {
                head_lines.push(&text[at..self.line_end(at)]);
                at = self.next_line(at);
            }
            if head_lines.is_empty() || at >= text.len() {
                return None;
            }
        }
        let columns = self.dashes_at(at)?;
        at = self.next_line(at);
        if at >= text.len() || self.blank_at(at) {
            return None;
        }
        let transpose = |lines: &[&str]| -> Vec<Vec<String>> {
            let mut cells = vec![Vec::new(); columns.len()];
            for line in lines {
                for (cell, part) in cells.iter_mut().zip(split_line(line, &columns)) {
                    cell.push(part);
                }
            }
            cells
        };
        let sample = if headless {
            transpose(&[&text[at..self.line_end(at)]])
        } else {
            transpose(&head_lines)
        };
        let alignments = sample
            .iter()
            .zip(&columns)
            .map(|(lines, column)| heading_alignment(lines, column.length))
            .collect();
        let mut rows = Vec::new();
        loop {
            let mut lines = Vec::new();
            while at < text.len() && !self.blank_at(at) && !self.is_table_footer(at) {
                lines.push(&text[at..self.line_end(at)]);
                at = self.next_line(at);
            }
            if !lines.is_empty() {
                if !may_fill(1, columns.len()) {
                    return None;
                }
                rows.push(transpose(&lines));
            }
            if at >= text.len() {
                return None;
            }
            if self.blank_at(at) {
                at = self.skip_blank_lines(at);
                continue;
            }
            break;
        }
        if rows.is_empty() {
            return None;
        }
        self.source.pos = self.next_line(at);
        let widths = dashed_widths(&columns, self.options.columns)
            .into_iter()
            .map(Some)
            .collect();
        let count = columns.len();
        let mut convert = |cells: Vec<Vec<String>>| {
            let cells = cells
                .into_iter()
                .map(|lines| {
                    let lines: Vec<&str> = lines
                        .iter()
                        .map(|line| line.trim_matches(scan::BLANK))
                        .collect();
                    self.plain_blocks(&lines.join("\n"))
                })
                .collect();
            simple_row(count, cells)
        };
        let head = if headless {
            Vec::new()
        } else {
            vec![convert(sample)]
        };
        let rows = rows.into_iter().map(convert).collect();
        Some(table(specs(alignments, widths), head, rows, Vec::new()))
    }

    // Grid tables

    fn grid_table(&mut self) -> Option<Table> {
        let start = self.source.pos;
        let text = self.text();
        let indent = scan::spaces(&text[start..]);
        if indent >= self.options.tab_stop
            || !is_grid_border(
                text[start + indent..self.line_end(start)].trim_end_matches(scan::BLANK),
            )
            || text[start..self.line_end(start)].contains('=')
        {
            return None;
        }
        let mut lines = Vec::new();
        let mut at = start;
        let mut last_border = (0, start);
        let mut has_open_row = false;
        while at < text.len() {
            let line = text[at..self.line_end(at)].trim_matches(scan::BLANK);
            let is_open = is_open_row(line);
            if !line.starts_with(['+', '|']) || !line.ends_with(['+', '|']) && !is_open {
                break;
            }
            lines.push(line);
            at = self.next_line(at);
            if is_grid_border(line) {
                last_border = (lines.len(), at);
                has_open_row = false;
            }
            has_open_row |= is_open;
        }
        // Pandoc would drop such a row below the table.
        if has_open_row {
            lines.truncate(last_border.0);
            at = last_border.1;
        }
        let grid = Grid::trace(&lines)?;
        self.source.pos = at;
        let edges = &grid.column_edges;
        let total = edges.last()? - edges.first()?;
        let line = (total + edges.len())
            .saturating_sub(3)
            .max(self.options.columns) as f64;
        let widths = edges
            .windows(2)
            .map(|edge| Some((edge[1] - edge[0]) as f64 / line))
            .collect();
        let mut rows: Vec<Row> = (1..grid.row_edges.len()).map(|_| row(Vec::new())).collect();
        let mut contents: Vec<Vec<Block>> = grid
            .cells
            .iter()
            .map(|cell| {
                let lines = cell.text.trim_end_matches('\n').matches('\n').count();
                let origin = self.source.origin_from(start, lines + 2);
                self.nested_blocks(cell.text.clone(), origin)
            })
            .collect();
        // One structured cell keeps every cell's paragraphs.
        if contents
            .iter()
            .all(|blocks| matches!(blocks.as_slice(), [] | [Block::Para(_) | Block::Plain(_)]))
        {
            contents = contents.into_iter().map(plain_cell).collect();
        }
        for (found, blocks) in grid.cells.iter().zip(contents) {
            rows[found.row].cells.push(Cell {
                row_span: found.row_span as i64,
                column_span: found.column_span as i64,
                ..cell(blocks)
            });
        }
        let foot = rows.split_off(grid.body_end);
        let body = rows.split_off(grid.head_end);
        Some(table(specs(grid.alignments, widths), rows, body, foot))
    }
}

/// Alignments and dash counts of a pipe table's separator line.
fn pipe_break(line: &str) -> Option<Vec<(Alignment, usize)>> {
    let line = line.trim_matches(scan::BLANK);
    let open = line.starts_with('|');
    let body = line.strip_prefix('|').unwrap_or(line);
    let body = body.strip_suffix('|').unwrap_or(body);
    let mut columns = Vec::new();
    for part in body.split(['|', '+']) {
        let part = part.trim_matches(scan::BLANK);
        let left = part.starts_with(':');
        let right = part.len() > 1 && part.ends_with(':');
        let dashes = part.trim_start_matches(':').trim_end_matches(':');
        let colons = usize::from(left) + usize::from(right);
        if dashes.is_empty()
            || dashes.len() + colons != part.len()
            || dashes.bytes().any(|byte| byte != b'-')
            || columns.len() == MAX_COLUMNS
        {
            return None;
        }
        let alignment = match (left, right) {
            (true, true) => Alignment::Center,
            (true, false) => Alignment::Left,
            (false, true) => Alignment::Right,
            (false, false) => Alignment::Default,
        };
        columns.push((alignment, part.len()));
    }
    (open || columns.len() > 1).then_some(columns)
}

fn is_grid_border(line: &str) -> bool {
    line.len() > 2
        && line.starts_with('+')
        && line.ends_with('+')
        && line.contains(['-', '='])
        && line
            .bytes()
            .all(|byte| matches!(byte, b'+' | b'-' | b'=' | b':'))
}

/// Whether the row of a grid table lacks its closing bar.
fn is_open_row(line: &str) -> bool {
    line == "|" || line.starts_with('|') && !line.ends_with(['+', '|'])
}

struct GridCell {
    row: usize,
    row_span: usize,
    column_span: usize,
    text: String,
}

struct Grid {
    column_edges: Vec<usize>,
    row_edges: Vec<usize>,
    cells: Vec<GridCell>,
    alignments: Vec<Alignment>,
    head_end: usize,
    body_end: usize,
}

/// Fills the second terminal cell of a wide character.
const WIDE_TAIL: char = '\u{0}';
const MAX_GRID_AREA: usize = 16 * 1024 * 1024;

impl Grid {
    /// Trace the cell rectangles outlined by `+`, `-`, `=`, `:` and `|`.
    fn trace(lines: &[&str]) -> Option<Self> {
        let mut raster: Vec<Vec<char>> = lines
            .iter()
            .map(|line| {
                let mut cells = Vec::with_capacity(line.len());
                for ch in line.chars() {
                    cells.push(ch);
                    if ch.width() == Some(2) {
                        cells.push(WIDE_TAIL);
                    }
                }
                cells
            })
            .collect();
        // An open row needs room for its bar. Pandoc puts the bar in the place of
        // the last character if there is none.
        let widths = raster.iter().zip(lines);
        let width = widths
            .map(|(line, source)| line.len() + usize::from(is_open_row(source)))
            .max()?;
        let height = raster.len();
        if height < 3 || width * height > MAX_GRID_AREA || !is_grid_border(lines[height - 1]) {
            return None;
        }
        let has_inner_border = lines[1..height - 1].iter().any(|line| is_grid_border(line));
        for (index, (line, source)) in raster.iter_mut().zip(lines).enumerate() {
            if line.len() == width {
                continue;
            }
            if is_grid_border(source) {
                let edge = line.len() - 1;
                let fill = line[..edge]
                    .iter()
                    .rev()
                    .copied()
                    .find(|ch| matches!(ch, '-' | '=' | ':'))?;
                if (index == 0 || index + 1 == height) && !has_inner_border {
                    let extra = width - line.len();
                    line.splice(edge..edge, std::iter::repeat_n(fill, extra));
                } else {
                    line.resize(width - 1, fill);
                    line.push('+');
                }
            } else {
                let closes_row = source.ends_with('|') || is_open_row(source);
                line.resize(width, ' ');
                if closes_row {
                    line[width - 1] = '|';
                }
            }
        }
        let horizontal = |ch: char| matches!(ch, '-' | '=' | ':' | '+');
        let vertical = |ch: char| matches!(ch, '|' | '+');
        let mut taken = vec![false; width * height];
        let mut found = Vec::new();
        for top in 0..height - 1 {
            for left in 0..width - 1 {
                if raster[top][left] != '+' || taken[top * width + left] {
                    continue;
                }
                let Some((bottom, right)) = rectangle(&raster, top, left, &horizontal, &vertical)
                else {
                    continue;
                };
                for line in top..bottom {
                    for column in left..right {
                        taken[line * width + column] = true;
                    }
                }
                found.push((top, left, bottom, right));
            }
        }
        // Every position must belong to one cell.
        if (0..height - 1).any(|line| (0..width - 1).any(|column| !taken[line * width + column])) {
            return None;
        }
        let mut column_edges: Vec<usize> = found.iter().flat_map(|c| [c.1, c.3]).collect();
        // A border as wide as the table divides columns that no row divides.
        for (line, source) in raster.iter().zip(lines) {
            if is_grid_border(source) && source.len() == width {
                let marks = line.iter().enumerate().filter(|(_, ch)| **ch == '+');
                column_edges.extend(marks.map(|(column, _)| column));
            }
        }
        let mut row_edges: Vec<usize> = found.iter().flat_map(|c| [c.0, c.2]).collect();
        for edges in [&mut column_edges, &mut row_edges] {
            edges.sort_unstable();
            edges.dedup();
        }
        let index = |edges: &[usize], at: usize| edges.binary_search(&at).unwrap_or(0);
        let cells = found
            .iter()
            .map(|&(top, left, bottom, right)| GridCell {
                row: index(&row_edges, top),
                row_span: index(&row_edges, bottom) - index(&row_edges, top),
                column_span: index(&column_edges, right) - index(&column_edges, left),
                text: cell_text(&raster, top, left, bottom, right),
            })
            .collect();
        let double: Vec<usize> = (1..row_edges.len())
            .filter(|index| raster[row_edges[*index]].contains(&'='))
            .collect();
        let rows = row_edges.len() - 1;
        let (head_end, body_end) = match double.as_slice() {
            [] => (0, rows),
            [.., foot, last] if *last == rows => (double[0], *foot),
            [head, ..] => (*head, rows),
        };
        let marks = &raster[if head_end > 0 { row_edges[head_end] } else { 0 }];
        let alignments = column_edges
            .windows(2)
            .map(
                |edge| match (marks[edge[0] + 1] == ':', marks[edge[1] - 1] == ':') {
                    (true, true) => Alignment::Center,
                    (true, false) => Alignment::Left,
                    (false, true) => Alignment::Right,
                    (false, false) => Alignment::Default,
                },
            )
            .collect();
        Some(Self {
            column_edges,
            row_edges,
            cells,
            alignments,
            head_end,
            body_end,
        })
    }
}

/// Smallest closed rectangle whose upper left corner is at (`top`, `left`).
fn rectangle(
    raster: &[Vec<char>],
    top: usize,
    left: usize,
    horizontal: &impl Fn(char) -> bool,
    vertical: &impl Fn(char) -> bool,
) -> Option<(usize, usize)> {
    let width = raster[top].len();
    for right in left + 1..width {
        if !horizontal(raster[top][right]) {
            return None;
        }
        if raster[top][right] != '+' {
            continue;
        }
        for (bottom, line) in raster.iter().enumerate().skip(top + 1) {
            if !vertical(line[left]) || !vertical(line[right]) {
                break;
            }
            if line[left] == '+'
                && line[right] == '+'
                && right - left > 1
                && bottom - top > 1
                && line[left..=right].iter().all(|ch| horizontal(*ch))
            {
                return Some((bottom, right));
            }
        }
    }
    None
}

fn cell_text(raster: &[Vec<char>], top: usize, left: usize, bottom: usize, right: usize) -> String {
    let lines: Vec<String> = raster[top + 1..bottom]
        .iter()
        .map(|line| {
            let text: String = line[left + 1..right]
                .iter()
                .filter(|ch| **ch != WIDE_TAIL)
                .collect();
            text.trim_end_matches(scan::BLANK).to_owned()
        })
        .collect();
    let indented = lines
        .iter()
        .all(|line| line.is_empty() || line.starts_with(' '));
    let mut text = String::new();
    for line in &lines {
        let line = if indented {
            line.strip_prefix(' ').unwrap_or(line)
        } else {
            line
        };
        text.push_str(line);
        text.push('\n');
    }
    text
}
