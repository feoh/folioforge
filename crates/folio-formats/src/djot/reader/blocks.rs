//! Djot block parsing: a line-by-line container parser in the style of the
//! reference library.
//!
//! Each line is first matched against the open containers (block quotes need
//! their `>`, list items and footnotes need indentation beyond their marker,
//! a div ends at a long enough closing fence). Paragraphs and headings are
//! never interrupted by another block start; a paragraph also continues
//! lazily when the containers around it do not match. Reference and
//! footnote definitions are collected separately, and headings get their
//! identifiers when they close, in document order.
use super::ast::{
    Alignment, Block, BlockKind, Cell, InlineKind, ListKind, OrderedDelim, OrderedStyle,
    SourcePoint, SourcePos, SourceText,
};
use super::attr::{self, Attr};
use super::{inlines, is_space};
use std::collections::{HashMap, HashSet};

/// Everything the block parser produces.
pub(super) struct Parsed {
    pub(super) blocks: Vec<Block>,
    pub(super) references: HashMap<String, (String, Attr)>,
    pub(super) auto_references: HashMap<String, String>,
    pub(super) footnotes: HashMap<String, Vec<Block>>,
}

/// Open containers allowed at once; later passes recurse once per level.
const MAX_DEPTH: usize = 512;

/// `source_positions` records the source range of every node, as the
/// `sourcepos` extension needs it.
pub(super) fn parse(text: &str, source_positions: bool) -> Result<Parsed, String> {
    let lines: Vec<Vec<char>> = text
        .split('\n')
        .map(|line| line.chars().collect())
        .collect();
    let mut parser = BlockParser {
        lines,
        source_positions,
        closing: SourcePoint::default(),
        previous_end: SourcePoint::default(),
        open_break: false,
        open_table: false,
        on_blank_line: false,
        after_attributes: false,
        attributes_end: false,
        stack: vec![Open::new(
            Kind::Document,
            Attr::default(),
            SourcePoint::default(),
        )],
        pending_attr: Attr::default(),
        blank_after_attr: false,
        references: HashMap::new(),
        auto_references: HashMap::new(),
        footnotes: HashMap::new(),
        used_ids: HashSet::new(),
        error: None,
    };
    let mut index = 0;
    while index < parser.lines.len() {
        index = parser.process_line(index);
        if parser.stack.len() > MAX_DEPTH {
            return Err(format!(
                "line {index}: block nesting exceeds {MAX_DEPTH} levels"
            ));
        }
    }
    parser.closing = parser.previous_end;
    parser.close_to(1);
    let mut document = parser.stack.pop().expect("the document is always open");
    parser.close_sections(&mut document, 0, parser.closing);
    if let Some(error) = parser.error {
        return Err(error);
    }
    Ok(Parsed {
        blocks: document.children,
        references: parser.references,
        auto_references: parser.auto_references,
        footnotes: parser.footnotes,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Marker {
    Bullet(char),
    Task(char, bool),
    Definition,
    Ordered {
        delim: OrderedDelim,
        styles: Vec<OrderedStyle>,
        text: String,
    },
}

impl Marker {
    fn continues(&self, list: &ListState) -> bool {
        match (self, &list.marker) {
            (Marker::Bullet(a), Marker::Bullet(b)) => a == b,
            (Marker::Task(a, _), Marker::Task(b, _)) => a == b,
            (Marker::Definition, Marker::Definition) => true,
            (
                Marker::Ordered { delim, styles, .. },
                Marker::Ordered {
                    delim: list_delim, ..
                },
            ) => delim == list_delim && list.styles.iter().any(|style| styles.contains(style)),
            _ => false,
        }
    }
}

/// A run of items with compatible markers; one list container holds
/// consecutive runs, each of which becomes its own list.
struct ListState {
    /// The first item's marker.
    marker: Marker,
    /// Ordered styles still consistent with every item so far.
    styles: Vec<OrderedStyle>,
    items: Vec<Item>,
    /// A blank line was seen while this was the innermost open list.
    pending_blank: bool,
    loose: bool,
    source_pos: SourcePos,
}

struct Item {
    blocks: Vec<Block>,
    empty: bool,
    checked: bool,
}

struct TableState {
    rows: Vec<Vec<Cell>>,
    alignments: Vec<Alignment>,
}

enum Kind {
    Document,
    BlockQuote,
    /// Runs of items, the current one last.
    List(Vec<ListState>),
    ListItem {
        column: usize,
        checked: bool,
        /// Nothing but blank lines so far.
        empty: bool,
    },
    Footnote {
        label: String,
        column: usize,
    },
    Div {
        fence: usize,
    },
    Para(Vec<SourceText>),
    Heading {
        level: usize,
        lines: Vec<SourceText>,
        /// Where the sections that this heading closes stop.
        sections_end: SourcePoint,
    },
    Code {
        fence: usize,
        column: usize,
        info: String,
        text: String,
    },
    Table(TableState),
    /// The blocks of a table caption.
    Caption,
    Reference {
        label: String,
        url: String,
    },
    /// Block attributes still missing their closing brace, or (once
    /// `failed`) a paragraph that ends with its current line.
    Attributes {
        column: usize,
        lines: Vec<SourceText>,
        failed: bool,
    },
}

/// A heading and the blocks after it, until a heading of the same or a
/// higher level closes it.
struct Section {
    level: usize,
    attr: Attr,
    start: SourcePoint,
    blocks: Vec<Block>,
}

struct Open {
    kind: Kind,
    attr: Attr,
    start: SourcePoint,
    children: Vec<Block>,
    /// Open sections, outermost first.
    sections: Vec<Section>,
}

impl Open {
    fn new(kind: Kind, attr: Attr, start: SourcePoint) -> Self {
        Self {
            kind,
            attr,
            start,
            children: Vec::new(),
            sections: Vec::new(),
        }
    }

    fn last_block(&self) -> Option<&Block> {
        match self.sections.last() {
            Some(section) => section.blocks.last(),
            None => self.children.last(),
        }
    }

    /// Whether a caption can follow: the last block is a table.
    fn takes_caption(&self) -> bool {
        self.last_block()
            .is_some_and(|block| matches!(block.kind, BlockKind::Table { .. }))
    }

    fn last_block_mut(&mut self) -> Option<&mut Block> {
        match self.sections.last_mut() {
            Some(section) => section.blocks.last_mut(),
            None => self.children.last_mut(),
        }
    }
}

struct BlockParser {
    lines: Vec<Vec<char>>,
    source_positions: bool,
    /// Where the containers that the current line closes stop.
    closing: SourcePoint,
    /// The end of the previous line.
    previous_end: SourcePoint,
    /// The last block is a thematic break, which stops at the next line.
    open_break: bool,
    /// The last block is a table, which takes the blank lines after it.
    open_table: bool,
    on_blank_line: bool,
    /// The previous line ended block attributes.
    after_attributes: bool,
    attributes_end: bool,
    stack: Vec<Open>,
    pending_attr: Attr,
    blank_after_attr: bool,
    references: HashMap<String, (String, Attr)>,
    auto_references: HashMap<String, String>,
    footnotes: HashMap<String, Vec<Block>>,
    used_ids: HashSet<String>,
    error: Option<String>,
}

fn skip_spaces(line: &[char], mut pos: usize) -> usize {
    while pos < line.len() && matches!(line[pos], ' ' | '\t') {
        pos += 1;
    }
    pos
}

/// The column of `pos`, counted from 0 and with tabs.
fn column_of(line: &[char], pos: usize) -> usize {
    line[..pos.min(line.len())]
        .iter()
        .fold(1, |column, &ch| inlines::next_column(column, ch)) as usize
        - 1
}

fn is_blank(line: &[char], pos: usize) -> bool {
    line[pos.min(line.len())..].iter().all(|ch| is_space(*ch))
}

fn rest(line: &[char], pos: usize) -> String {
    line[pos.min(line.len())..].iter().collect()
}

fn trimmed(line: &[char], pos: usize) -> String {
    rest(line, pos).trim_matches(is_space).to_owned()
}

/// Paragraph-like content of a line: leading whitespace removed, trailing
/// whitespace kept (it matters inside verbatim spans).
fn content_of(line: &[char], number: usize, mut pos: usize) -> SourceText {
    while line.get(pos).is_some_and(|ch| is_space(*ch)) {
        pos += 1;
    }
    SourceText {
        text: rest(line, pos),
        start: point(line, number, pos),
        padding: 0,
    }
}

/// The lines without the white space around the text that they form.
fn trim_lines(mut lines: Vec<SourceText>) -> Vec<SourceText> {
    while let Some(last) = lines.last_mut() {
        last.text
            .truncate(last.text.trim_end_matches(is_space).len());
        if !last.text.is_empty() {
            break;
        }
        lines.pop();
    }
    let blank = lines.iter().take_while(|line| line.text.is_empty()).count();
    lines.drain(..blank);
    lines
}

/// The place of `line[pos]` in the line with this zero-based number.
fn point(line: &[char], number: usize, pos: usize) -> SourcePoint {
    SourcePoint {
        line: number as u32 + 1,
        column: line[..pos.min(line.len())]
            .iter()
            .fold(1, |column, &ch| inlines::next_column(column, ch)),
    }
}

/// The place just before `line[pos]`.
fn point_before(line: &[char], number: usize, pos: usize) -> SourcePoint {
    let mut point = point(line, number, pos);
    point.column -= 1;
    point
}

fn count(line: &[char], pos: usize, ch: char) -> usize {
    line[pos.min(line.len())..]
        .iter()
        .take_while(|&&c| c == ch)
        .count()
}

/// `>` followed by a space or the end of the line; returns the content position.
fn block_quote_marker(line: &[char], pos: usize) -> Option<usize> {
    let pos = skip_spaces(line, pos);
    if line.get(pos) != Some(&'>') {
        return None;
    }
    match line.get(pos + 1) {
        None => Some(pos + 1),
        Some(' ') => Some(pos + 2),
        Some(ch) if is_space(*ch) => Some(pos + 1),
        Some(_) => None,
    }
}

fn caption_marker(line: &[char], pos: usize) -> bool {
    line.get(pos) == Some(&'^') && line.get(pos + 1) == Some(&' ')
}

fn heading_level(line: &[char], pos: usize) -> Option<usize> {
    let level = count(line, pos, '#');
    if level == 0 {
        return None;
    }
    match line.get(pos + level) {
        None => Some(level),
        Some(ch) if is_space(*ch) => Some(level),
        Some(_) => None,
    }
}

fn closing_code_fence(line: &[char], pos: usize, fence: usize) -> bool {
    let pos = skip_spaces(line, pos);
    let run = count(line, pos, '`');
    run >= fence && is_blank(line, pos + run)
}

fn closing_div_fence(line: &[char], pos: usize, fence: usize) -> bool {
    let pos = skip_spaces(line, pos);
    let run = count(line, pos, ':');
    run >= fence && is_blank(line, pos + run)
}

fn is_thematic_break(line: &[char], pos: usize) -> bool {
    let mut marks = 0;
    for &ch in &line[pos.min(line.len())..] {
        match ch {
            '-' | '*' => marks += 1,
            ch if is_space(ch) => {}
            _ => return false,
        }
    }
    marks >= 3
}

fn roman_value(text: &str) -> Option<i64> {
    let mut total = 0i64;
    let mut previous = 0i64;
    for ch in text.chars().rev() {
        let value = match ch.to_ascii_lowercase() {
            'i' => 1,
            'v' => 5,
            'x' => 10,
            'l' => 50,
            'c' => 100,
            'd' => 500,
            'm' => 1000,
            _ => return None,
        };
        if value < previous {
            total -= value;
        } else {
            total += value;
            previous = value;
        }
    }
    Some(total)
}

fn ordered_value(style: OrderedStyle, text: &str) -> i64 {
    match style {
        OrderedStyle::Decimal => text.parse().unwrap_or(1),
        OrderedStyle::LowerAlpha | OrderedStyle::UpperAlpha => text
            .chars()
            .next()
            .map_or(1, |ch| i64::from(ch.to_ascii_lowercase() as u8 - b'a') + 1),
        OrderedStyle::LowerRoman | OrderedStyle::UpperRoman => roman_value(text).unwrap_or(1),
    }
}

/// A list item marker at `pos`; returns it with the position of the content.
fn list_marker(line: &[char], pos: usize) -> Option<(Marker, usize)> {
    let followed_by_space = |index: usize| match line.get(index) {
        None => true,
        Some(ch) => is_space(*ch),
    };
    let first = *line.get(pos)?;
    if matches!(first, '-' | '*' | '+') && followed_by_space(pos + 1) {
        let after = skip_spaces(line, pos + 1);
        if line.get(after) == Some(&'[')
            && line.get(after + 2) == Some(&']')
            && followed_by_space(after + 3)
        {
            if let Some(&state) = line.get(after + 1) {
                if matches!(state, ' ' | 'x' | 'X') {
                    return Some((
                        Marker::Task(first, state != ' '),
                        skip_spaces(line, after + 3),
                    ));
                }
            }
        }
        return Some((Marker::Bullet(first), after));
    }
    if first == ':' && followed_by_space(pos + 1) {
        return Some((Marker::Definition, skip_spaces(line, pos + 1)));
    }
    let parenthesized = first == '(';
    let start = if parenthesized { pos + 1 } else { pos };
    let mut end = start;
    while end < line.len() && line[end].is_ascii_alphanumeric() {
        end += 1;
    }
    if end == start {
        return None;
    }
    let text: String = line[start..end].iter().collect();
    let delim = match (parenthesized, line.get(end)) {
        (true, Some(')')) => OrderedDelim::TwoParens,
        (false, Some(')')) => OrderedDelim::OneParen,
        (false, Some('.')) => OrderedDelim::Period,
        _ => return None,
    };
    if !followed_by_space(end + 1) {
        return None;
    }
    let styles = if text.chars().all(|ch| ch.is_ascii_digit()) {
        if text.len() > 9 {
            return None;
        }
        vec![OrderedStyle::Decimal]
    } else if text.chars().count() == 1 {
        let ch = text.chars().next()?;
        let (alpha, roman) = if ch.is_ascii_lowercase() {
            (OrderedStyle::LowerAlpha, OrderedStyle::LowerRoman)
        } else if ch.is_ascii_uppercase() {
            (OrderedStyle::UpperAlpha, OrderedStyle::UpperRoman)
        } else {
            return None;
        };
        match ch.to_ascii_lowercase() {
            'i' => vec![roman, alpha],
            'v' | 'x' | 'l' | 'c' | 'd' | 'm' => vec![alpha, roman],
            _ => vec![alpha],
        }
    } else if text.chars().all(|ch| "ivxlcdm".contains(ch)) {
        vec![OrderedStyle::LowerRoman]
    } else if text.chars().all(|ch| "IVXLCDM".contains(ch)) {
        vec![OrderedStyle::UpperRoman]
    } else {
        return None;
    };
    Some((
        Marker::Ordered {
            delim,
            styles,
            text,
        },
        skip_spaces(line, end + 1),
    ))
}

/// The text of a table cell and where it is in its line.
struct CellText {
    text: String,
    pos: usize,
    padding: usize,
}

/// Split a table row into raw cell texts, or `None` when the line is not a
/// row. Escaped bars and bars inside verbatim do not separate cells.
fn table_cells(line: &[char], pos: usize) -> Option<Vec<CellText>> {
    let pos = skip_spaces(line, pos);
    let mut end = line.len();
    while end > pos && is_space(line[end - 1]) {
        end -= 1;
    }
    if line.get(pos) != Some(&'|') || end < pos + 1 {
        return None;
    }
    if end == pos + 1 {
        return Some(Vec::new());
    }
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut index = pos + 1;
    let mut closed = false;
    while index < end {
        closed = false;
        match line[index] {
            '\\' if index + 1 < end => {
                cell.push('\\');
                cell.push(line[index + 1]);
                index += 2;
            }
            '`' => {
                let run = count(line, index, '`');
                let mut search = index + run;
                let mut close = None;
                while search < end {
                    if line[search] == '`' {
                        let length = count(line, search, '`');
                        if length == run {
                            close = Some(search + length);
                            break;
                        }
                        search += length;
                    } else {
                        search += 1;
                    }
                }
                let stop = close.unwrap_or(end).min(end);
                cell.extend(&line[index..stop]);
                index = stop;
            }
            '|' => {
                let content = cell.trim_start_matches(is_space);
                let mut text = content.trim_end_matches(' ').to_owned();
                if text.ends_with('\\') && content.len() > text.len() {
                    text.push(' ');
                }
                // The white space here is ASCII; the text need not be.
                cells.push(CellText {
                    padding: content.len() - text.len(),
                    pos: index - content.chars().count(),
                    text,
                });
                cell.clear();
                closed = true;
                index += 1;
            }
            ch => {
                cell.push(ch);
                index += 1;
            }
        }
    }
    closed.then_some(cells)
}

fn separator_alignments(cells: &[CellText]) -> Option<Vec<Alignment>> {
    cells
        .iter()
        .map(|cell| {
            let cell = &cell.text;
            let left = cell.starts_with(':');
            let right = cell.ends_with(':') && cell.len() > 1;
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Alignment::Center,
                (true, false) => Alignment::Left,
                (false, true) => Alignment::Right,
                (false, false) => Alignment::Default,
            })
        })
        .collect()
}

/// `[label]:` at `pos`; returns the label and the position after the colon.
fn definition_label(line: &[char], pos: usize) -> Option<(String, usize)> {
    if line.get(pos) != Some(&'[') {
        return None;
    }
    let mut end = pos + 1;
    while end < line.len() && line[end] != ']' {
        end += 1;
    }
    if end >= line.len() || end == pos + 1 || line.get(end + 1) != Some(&':') {
        return None;
    }
    Some((line[pos + 1..end].iter().collect(), end + 2))
}

/// Attributes filling a whole block: anything but whitespace after the
/// closing brace makes them fail.
fn scan_block_attributes(text: &[char]) -> attr::Scan {
    match attr::scan(text, 0) {
        attr::Scan::Done(attr, end) if text[end..].iter().all(|ch| is_space(*ch)) => {
            attr::Scan::Done(attr, end)
        }
        attr::Scan::Done(..) => attr::Scan::Failed,
        other => other,
    }
}

fn code_fence(line: &[char], pos: usize) -> Option<(usize, String)> {
    let fence = count(line, pos, '`');
    if fence < 3 {
        return None;
    }
    let info = trimmed(line, pos + fence);
    if info.contains('`') || info.contains(is_space) {
        return None;
    }
    Some((fence, info))
}

fn div_fence(line: &[char], pos: usize) -> Option<(usize, String)> {
    let fence = count(line, pos, ':');
    if fence < 3 {
        return None;
    }
    let class = trimmed(line, pos + fence);
    if class.contains(is_space) {
        return None;
    }
    Some((fence, class))
}

impl BlockParser {
    fn tip(&self) -> &Open {
        self.stack.last().expect("the document is always open")
    }

    /// Match the line against the open containers without side effects:
    /// how many matched and where their content starts.
    fn match_containers(&self, line: &[char]) -> (usize, usize, usize) {
        let mut pos = 0;
        let mut matched = 1;
        let mut last_quote = 0;
        // A paragraph keeps the list items around it open, up to a list marker.
        let lazy = matches!(self.tip().kind, Kind::Para(_));
        while matched < self.stack.len() {
            let ok = match &self.stack[matched].kind {
                Kind::BlockQuote => match block_quote_marker(line, pos) {
                    Some(next) => {
                        pos = next;
                        last_quote = matched;
                        true
                    }
                    None => false,
                },
                Kind::List(_) | Kind::Document => true,
                Kind::ListItem { column, .. } => {
                    let start = skip_spaces(line, pos);
                    is_blank(line, pos)
                        || column_of(line, start) > *column
                        || lazy && list_marker(line, start).is_none()
                }
                Kind::Footnote { column, .. } => {
                    is_blank(line, pos) || column_of(line, skip_spaces(line, pos)) > *column
                }
                // Only a lazy paragraph line continues a caption.
                Kind::Caption => false,
                Kind::Div { .. } | Kind::Code { .. } => true,
                Kind::Para(_) => !is_blank(line, pos),
                Kind::Heading { level, .. } => {
                    let start = skip_spaces(line, pos);
                    let marks = count(line, start, '#');
                    !is_blank(line, pos) && (marks == 0 || marks == *level)
                }
                Kind::Table(_) => table_cells(line, pos).is_some(),
                Kind::Reference { .. } => {
                    // The space after a block quote marker counts.
                    let indent = pos - usize::from(pos > 0 && line[pos - 1] == ' ');
                    !is_blank(line, pos) && matches!(line.get(indent), Some(' ' | '\t'))
                }
                Kind::Attributes { column, failed, .. } => {
                    !failed && column_of(line, skip_spaces(line, pos)) > *column
                }
            };
            if !ok {
                break;
            }
            matched += 1;
        }
        (matched, pos, last_quote)
    }

    /// Process the line at `index`; returns the index of the next line.
    fn process_line(&mut self, index: usize) -> usize {
        let line = self.lines[index].clone();
        let (matched, pos, last_quote) = self.match_containers(&line);
        let end = point_before(&line, index, line.len());
        if self.source_positions {
            self.closing = self.closing_point(index, &line, pos, matched);
            let fenced = (1..matched).any(|depth| self.closes_div(&line, depth));
            let stop = if fenced { end } else { self.closing };
            if std::mem::take(&mut self.open_break) {
                self.stop_last_block(stop, |kind| matches!(kind, BlockKind::ThematicBreak));
            }
            if self.open_table {
                let blank = is_blank(&line, pos);
                self.open_table = blank;
                let inside = matched == self.stack.len() && !fenced;
                if blank || !inside {
                    let stop = if blank && inside { end } else { stop };
                    self.stop_last_block(stop, |kind| matches!(kind, BlockKind::Table { .. }));
                }
            }
        }
        self.on_blank_line = is_blank(&line, pos);
        self.after_attributes = std::mem::take(&mut self.attributes_end);
        let next = self.process_matched(index, &line, (matched, pos, last_quote));
        self.previous_end = end;
        next
    }

    /// Where the first container that the line does not continue stops.
    fn closing_point(
        &self,
        index: usize,
        line: &[char],
        pos: usize,
        matched: usize,
    ) -> SourcePoint {
        let blank = is_blank(line, pos);
        let consumed = match self.stack.get(matched).map(|open| &open.kind) {
            Some(Kind::BlockQuote) => return self.previous_end,
            Some(Kind::Table(_) | Kind::Caption) if !blank => return self.previous_end,
            Some(
                Kind::Table(_)
                | Kind::Para(_)
                | Kind::Caption
                | Kind::Heading { .. }
                | Kind::Attributes { .. },
            ) if blank => line.len(),
            Some(Kind::Heading { .. } | Kind::Attributes { .. }) => skip_spaces(line, pos),
            // A footnote consumes the indentation of its content.
            _ if self.stack[..matched]
                .iter()
                .any(|open| matches!(open.kind, Kind::Footnote { .. })) =>
            {
                skip_spaces(line, pos)
            }
            // The space after a block quote marker is not consumed yet.
            _ if pos > 0 && line[pos - 1] == ' ' => pos - 1,
            _ => pos,
        };
        point_before(line, index, consumed)
    }

    /// The last block, if it is of this kind, stops at `end`.
    fn stop_last_block(&mut self, end: SourcePoint, is_kind: impl Fn(&BlockKind) -> bool) {
        let tip = self.stack.last_mut().expect("the document is always open");
        if let Some(Block {
            kind,
            source_pos: Some(source_pos),
            ..
        }) = tip.last_block_mut()
        {
            if is_kind(kind) {
                source_pos.end = end;
            }
        }
    }

    /// Whether the line is the closing fence of the div at `depth`.
    fn closes_div(&self, line: &[char], depth: usize) -> bool {
        match &self.stack[depth].kind {
            Kind::Div { fence } => closing_div_fence(line, self.line_pos(line, depth), *fence),
            _ => false,
        }
    }

    fn process_matched(
        &mut self,
        index: usize,
        line: &[char],
        (matched, pos, last_quote): (usize, usize, usize),
    ) -> usize {
        let line_end = point_before(line, index, line.len());
        // A div's closing fence or a code block's content take the line.
        for depth in 1..matched {
            match &self.stack[depth].kind {
                Kind::Div { fence } => {
                    let inside_code =
                        matches!(self.tip().kind, Kind::Code { .. }) && matched == self.stack.len();
                    if !inside_code && closing_div_fence(line, self.line_pos(line, depth), *fence) {
                        self.closing = line_end;
                        self.close_to(depth);
                        self.mark_blank(last_quote, depth);
                        return index + 1;
                    }
                }
                Kind::Code { fence, column, .. } => {
                    let (fence, column) = (*fence, *column);
                    let mut start = self.line_pos(line, depth);
                    // The space after a block quote marker is indentation.
                    if start > 0 && start < line.len() && line[start - 1] == ' ' {
                        start -= 1;
                    }
                    if is_blank(line, start) {
                        self.mark_blank(last_quote, matched);
                    }
                    if closing_code_fence(line, start, fence) {
                        self.closing = line_end;
                        self.close_to(depth);
                        self.mark_blank(last_quote, depth);
                    } else {
                        let mut content = start;
                        let mut at = column_of(line, start);
                        while content < line.len()
                            && matches!(line[content], ' ' | '\t')
                            && at < column
                        {
                            at = inlines::next_column(at as u32 + 1, line[content]) as usize - 1;
                            content += 1;
                        }
                        if let Kind::Code { text, .. } = &mut self.stack[depth].kind {
                            text.push_str(&rest(line, content));
                            text.push('\n');
                        }
                    }
                    return index + 1;
                }
                _ => {}
            }
        }
        let blank = is_blank(line, pos);
        let all = matched == self.stack.len();
        if all && (!blank || matches!(self.tip().kind, Kind::Attributes { .. })) {
            let content = content_of(line, index, pos);
            match &mut self.stack.last_mut().expect("open").kind {
                Kind::Para(lines) => {
                    lines.push(content);
                    return index + 1;
                }
                Kind::Heading { level, lines, .. } => {
                    let start = skip_spaces(line, pos);
                    let text = if count(line, start, '#') == *level {
                        content_of(line, index, start + *level)
                    } else {
                        content
                    };
                    lines.push(text);
                    return index + 1;
                }
                Kind::Reference { url, .. } => {
                    url.extend(content.text.split_whitespace());
                    return index + 1;
                }
                Kind::Table(_) => {
                    self.table_row(index, line, pos);
                    return index + 1;
                }
                Kind::Attributes { lines, failed, .. } => {
                    lines.push(content);
                    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
                    let text: Vec<char> = texts.join("\n").chars().collect();
                    match scan_block_attributes(&text) {
                        attr::Scan::Done(attr, _) => {
                            self.stack.pop();
                            self.blank_after_attr = false;
                            self.pending_attr.merge(&attr);
                            self.attributes_end = true;
                        }
                        attr::Scan::Incomplete => {}
                        attr::Scan::Failed => *failed = true,
                    }
                    return index + 1;
                }
                _ => {}
            }
        }
        if !all
            && !blank
            && matches!(self.tip().kind, Kind::Para(_))
            && !self.interrupts_lazy_paragraph(line, pos, matched)
        {
            let content = content_of(line, index, pos);
            if let Kind::Para(lines) = &mut self.stack.last_mut().expect("open").kind {
                lines.push(content);
            }
            return index + 1;
        }
        self.close_to(matched);
        if blank {
            self.mark_blank(last_quote, self.stack.len());
            if !self.pending_attr.is_empty() {
                self.blank_after_attr = true;
            }
            return index + 1;
        }
        self.open_blocks(index, line, pos)
    }

    /// Attribute a blank line to the innermost open list below the
    /// innermost matched block quote. A closing fence counts as one. In an
    /// item with a section, the line belongs to that section.
    fn mark_blank(&mut self, last_quote: usize, matched: usize) {
        let mut in_section = false;
        for open in self.stack[last_quote..matched].iter_mut().rev() {
            match open.kind {
                Kind::ListItem { .. } => in_section = !open.sections.is_empty(),
                Kind::Footnote { .. } => return,
                _ => {}
            }
            if let Kind::List(runs) = &mut open.kind {
                if let Some(run) = runs.last_mut().filter(|_| !in_section) {
                    run.pending_blank = true;
                }
                return;
            }
        }
    }

    /// A block starts directly inside a list item: after a blank line, a
    /// quotation or a table it makes the list loose, unless it is a list itself or the first
    /// definition after a definition term.
    fn note_block_start(&mut self, is_list: bool) {
        let depth = self.stack.len();
        if depth < 2 {
            return;
        }
        let (lower, upper) = self.stack.split_at_mut(depth - 1);
        let item = &mut upper[0];
        let Kind::ListItem { empty, .. } = &mut item.kind else {
            return;
        };
        let first = std::mem::take(empty);
        if let Some(list) = match &mut lower[depth - 2].kind {
            Kind::List(runs) => runs.last_mut(),
            _ => None,
        } {
            let after_container = item.children.last().is_some_and(|block| {
                matches!(
                    block.kind,
                    BlockKind::BlockQuote(_) | BlockKind::Table { .. }
                )
            });
            if list.pending_blank || after_container && item.sections.is_empty() {
                let first_definition = matches!(list.marker, Marker::Definition)
                    && matches!(item.children.as_slice(), [term] if term.attr.is_empty());
                if !is_list && !first_definition && !first {
                    list.loose = true;
                }
                list.pending_blank = false;
            }
        }
    }

    /// The content position of the line inside the container at `depth`.
    fn line_pos(&self, line: &[char], depth: usize) -> usize {
        let mut pos = 0;
        for open in &self.stack[1..depth] {
            if let Kind::BlockQuote = open.kind {
                pos = block_quote_marker(line, pos).unwrap_or(pos);
            }
        }
        pos
    }

    /// Whether the line starts a block where the innermost matched container
    /// accepts one: inside a list only another item counts.
    fn interrupts_lazy_paragraph(&self, line: &[char], pos: usize, matched: usize) -> bool {
        if let Kind::List(_) = self.stack[matched - 1].kind {
            let pos = skip_spaces(line, pos);
            return list_marker(line, pos).is_some();
        }
        self.starts_block(line, pos)
            || self.stack[matched - 1].takes_caption()
                && caption_marker(line, skip_spaces(line, pos))
    }

    fn starts_block(&self, line: &[char], pos: usize) -> bool {
        let pos = skip_spaces(line, pos);
        block_quote_marker(line, pos).is_some()
            || heading_level(line, pos).is_some()
            || code_fence(line, pos).is_some()
            || div_fence(line, pos).is_some()
            || is_thematic_break(line, pos)
            || list_marker(line, pos).is_some()
            || table_cells(line, pos).is_some()
            || definition_label(line, pos).is_some()
            || line.get(pos) == Some(&'{')
    }

    /// Take the pending block attributes for a new block.
    fn take_attr(&mut self) -> Attr {
        if self.blank_after_attr {
            self.pending_attr = Attr::default();
            self.blank_after_attr = false;
        }
        std::mem::take(&mut self.pending_attr)
    }

    /// Take the attributes for a new block of the tip. Those of a list item go
    /// to each block directly in it, so not to blocks of a section that a
    /// heading of the level `heading` leaves open.
    fn take_child_attr(&mut self, heading: Option<usize>) -> Attr {
        let mut attr = self.take_attr();
        let tip = self.tip();
        let in_section = tip
            .sections
            .iter()
            .any(|section| heading.is_none_or(|level| section.level < level));
        if matches!(tip.kind, Kind::ListItem { .. }) && !in_section {
            attr.merge(&tip.attr);
        }
        attr
    }

    /// Open a container or leaf as a child of the tip.
    fn push_open(&mut self, kind: Kind, start: SourcePoint) {
        self.note_block_start(matches!(kind, Kind::List(_)));
        let attr = match kind {
            Kind::Reference { .. } => self.take_attr(),
            Kind::Heading { level, .. } => self.take_child_attr(Some(level)),
            _ => self.take_child_attr(None),
        };
        self.stack.push(Open::new(kind, attr, start));
    }

    /// The range from `start` to where the current line closes containers.
    fn range_from(&self, start: SourcePoint) -> Option<SourcePos> {
        self.source_positions.then_some(SourcePos {
            start,
            end: self.closing,
        })
    }

    /// Add a finished leaf block to the tip.
    fn add_leaf(&mut self, kind: BlockKind, start: SourcePoint) {
        self.note_block_start(false);
        let attr = self.take_child_attr(None);
        self.push_child(Block {
            attr,
            source_pos: self.range_from(start),
            kind,
        });
    }

    /// A list container stays open only for another item.
    fn close_list_unless(&mut self, marker: Option<&Marker>) {
        if matches!(self.tip().kind, Kind::List(_)) && marker.is_none() {
            let depth = self.stack.len() - 1;
            self.close_to(depth);
        }
    }

    fn open_blocks(&mut self, index: usize, line: &[char], mut pos: usize) -> usize {
        loop {
            // One line can open any number of blocks. The caller reports it.
            if self.stack.len() > MAX_DEPTH {
                return index + 1;
            }
            pos = skip_spaces(line, pos);
            let start = if self.source_positions {
                point(line, index, pos)
            } else {
                SourcePoint::default()
            };
            let marker = list_marker(line, pos).filter(|_| !is_thematic_break(line, pos));
            self.close_list_unless(marker.as_ref().map(|(marker, _)| marker));
            if let Some(next) = block_quote_marker(line, pos) {
                self.push_open(Kind::BlockQuote, start);
                pos = next;
                if is_blank(line, pos) {
                    return index + 1;
                }
                continue;
            }
            if let Some(level) = heading_level(line, pos) {
                let text = content_of(line, index, pos + level);
                let last = self.tip().last_block().and_then(|block| block.source_pos);
                let mut sections_end = self.previous_end;
                if self.after_attributes {
                    sections_end = SourcePoint {
                        column: start.column.saturating_sub(1),
                        ..start
                    };
                }
                if let Some(last) = last {
                    sections_end = sections_end.max(last.end);
                }
                self.push_open(
                    Kind::Heading {
                        level,
                        lines: vec![text],
                        sections_end,
                    },
                    start,
                );
                return index + 1;
            }
            if let Some((fence, info)) = code_fence(line, pos) {
                self.push_open(
                    Kind::Code {
                        fence,
                        column: column_of(line, pos),
                        info,
                        text: String::new(),
                    },
                    start,
                );
                return index + 1;
            }
            if let Some((fence, class)) = div_fence(line, pos) {
                let mut attr = Attr::default();
                if !class.is_empty() {
                    attr.insert("class", class);
                }
                self.note_block_start(false);
                attr.merge(&self.take_child_attr(None));
                self.stack.push(Open::new(Kind::Div { fence }, attr, start));
                return index + 1;
            }
            if is_thematic_break(line, pos) {
                self.add_leaf(BlockKind::ThematicBreak, start);
                self.open_break = true;
                return index + 1;
            }
            if let Some((marker, content)) = marker {
                self.open_item(marker, column_of(line, pos), start);
                pos = content;
                if is_blank(line, pos) {
                    return index + 1;
                }
                continue;
            }
            if table_cells(line, pos).is_some() {
                self.push_open(
                    Kind::Table(TableState {
                        rows: Vec::new(),
                        alignments: Vec::new(),
                    }),
                    start,
                );
                self.table_row(index, line, pos);
                return index + 1;
            }
            if let Some((label, after)) = definition_label(line, pos) {
                if let Some(note) = label.strip_prefix('^') {
                    self.push_open(
                        Kind::Footnote {
                            label: note.to_owned(),
                            column: column_of(line, pos),
                        },
                        start,
                    );
                    pos = after;
                    if is_blank(line, pos) {
                        return index + 1;
                    }
                    continue;
                }
                self.push_open(
                    Kind::Reference {
                        label,
                        url: rest(line, after).split_whitespace().collect(),
                    },
                    start,
                );
                return index + 1;
            }
            if line.get(pos) == Some(&'{') {
                return self.attribute_block(index, line, pos);
            }
            if caption_marker(line, pos)
                && self.tip().takes_caption()
                && (self.pending_attr.is_empty() || self.blank_after_attr)
            {
                self.stack
                    .push(Open::new(Kind::Caption, Attr::default(), start));
                pos += 1;
                if is_blank(line, pos) {
                    self.close_to(self.stack.len() - 1);
                    return index + 1;
                }
                continue;
            }
            let text = content_of(line, index, pos);
            self.push_open(Kind::Para(vec![text]), start);
            return index + 1;
        }
    }

    fn open_item(&mut self, marker: Marker, column: usize, start: SourcePoint) {
        let closing = self.closing;
        let new_run = |marker: &Marker| ListState {
            marker: marker.clone(),
            styles: match marker {
                Marker::Ordered { styles, .. } => styles.clone(),
                _ => Vec::new(),
            },
            items: Vec::new(),
            pending_blank: false,
            loose: false,
            source_pos: SourcePos {
                start,
                end: closing,
            },
        };
        if let Kind::List(runs) = &mut self.stack.last_mut().expect("open").kind {
            match runs.last_mut() {
                Some(list) if marker.continues(list) => {
                    if let Marker::Ordered { styles, .. } = &marker {
                        list.styles.retain(|style| styles.contains(style));
                    }
                    if list.pending_blank
                        && list.items.last().is_some_and(|item| {
                            // A table takes the blank lines after it.
                            let table = matches!(
                                item.blocks.last(),
                                Some(Block {
                                    kind: BlockKind::Table { .. },
                                    ..
                                })
                            );
                            !item.empty && !table
                        })
                    {
                        list.loose = true;
                    }
                    list.pending_blank = false;
                }
                _ => {
                    if let Some(list) = runs.last_mut() {
                        list.source_pos.end = closing;
                    }
                    runs.push(new_run(&marker));
                }
            }
        } else {
            self.push_open(Kind::List(vec![new_run(&marker)]), start);
        }
        let checked = matches!(marker, Marker::Task(_, true));
        // Attributes at the end of the previous item become those of this one.
        let attr = self.take_attr();
        self.stack.push(Open::new(
            Kind::ListItem {
                column,
                checked,
                empty: true,
            },
            attr,
            start,
        ));
    }

    fn table_row(&mut self, index: usize, line: &[char], pos: usize) {
        let Some(cells) = table_cells(line, pos).filter(|cells| !cells.is_empty()) else {
            return;
        };
        let Kind::Table(table) = &mut self.stack.last_mut().expect("open").kind else {
            return;
        };
        if let Some(alignments) = separator_alignments(&cells) {
            if let Some(last) = table.rows.last_mut() {
                let mut header: Vec<Cell> = last
                    .drain(..)
                    .zip(alignments.iter())
                    .map(|(mut cell, &alignment)| {
                        cell.head = true;
                        cell.alignment = alignment;
                        cell
                    })
                    .collect();
                std::mem::swap(last, &mut header);
            }
            table.alignments = alignments;
            return;
        }
        let alignments = table.alignments.clone();
        let (mut scanned, mut start) = (0, point(line, index, 0));
        let row = cells
            .into_iter()
            .enumerate()
            .map(|(column, cell)| {
                while scanned < cell.pos {
                    start.column = inlines::next_column(start.column, line[scanned]);
                    scanned += 1;
                }
                let text = SourceText {
                    text: cell.text,
                    start,
                    padding: cell.padding as u32,
                };
                (column, text)
            })
            .map(|(column, text)| Cell {
                head: false,
                alignment: alignments
                    .get(column)
                    .copied()
                    .unwrap_or(Alignment::Default),
                inlines: self.inlines(&[text]),
            })
            .collect();
        if let Kind::Table(table) = &mut self.stack.last_mut().expect("open").kind {
            table.rows.push(row);
        }
    }

    /// A line starting with `{`: block attributes, possibly continued on
    /// more indented lines, or (when they do not parse) a paragraph.
    fn attribute_block(&mut self, index: usize, line: &[char], pos: usize) -> usize {
        self.note_block_start(false);
        let text: Vec<char> = line[pos..].to_vec();
        let scan = scan_block_attributes(&text);
        if let attr::Scan::Done(attr, _) = scan {
            self.blank_after_attr = false;
            self.pending_attr.merge(&attr);
            self.attributes_end = true;
            return index + 1;
        }
        self.stack.push(Open::new(
            Kind::Attributes {
                column: column_of(line, pos),
                lines: vec![content_of(line, index, pos)],
                // Pandoc still reads an indented line after `{=` and the like.
                failed: scan == attr::Scan::Failed
                    && text.get(1).is_none_or(|&next| {
                        is_space(next) || attr::is_key_char(next) || ".#%}".contains(next)
                    }),
            },
            Attr::default(),
            point(line, index, pos),
        ));
        index + 1
    }

    fn inlines(&mut self, lines: &[SourceText]) -> Vec<super::ast::Inline> {
        inlines::parse(lines, self.source_positions).unwrap_or_else(|error| {
            self.error.get_or_insert(error);
            Vec::new()
        })
    }

    /// Close every open container from `depth` upward.
    fn close_to(&mut self, depth: usize) {
        while self.stack.len() > depth {
            let open = self.stack.pop().expect("open");
            self.finish(open);
        }
    }

    /// Close the container's sections whose level is at least `level`,
    /// assigning heading identifiers in closing order. They stop at `end`.
    fn close_sections(&mut self, open: &mut Open, level: usize, end: SourcePoint) {
        while open
            .sections
            .last()
            .is_some_and(|section| section.level >= level)
        {
            let Some(section) = open.sections.pop() else {
                break;
            };
            let text = match section.blocks.first() {
                Some(Block {
                    kind: BlockKind::Heading(_, content),
                    ..
                }) => inlines::plain_text(content),
                _ => String::new(),
            };
            let mut attr = section.attr;
            let id = match attr.identifier() {
                Some(id) => id.to_owned(),
                None => {
                    let id = self.unique_id(&identifier(&text));
                    attr.insert("id", id.clone());
                    id
                }
            };
            self.used_ids.insert(id.clone());
            self.auto_references
                .insert(inlines::normalize_label(&text), format!("#{id}"));
            let block = Block {
                attr,
                source_pos: self.source_positions.then_some(SourcePos {
                    start: section.start,
                    end,
                }),
                kind: BlockKind::Section(section.blocks),
            };
            match open.sections.last_mut() {
                Some(parent) => parent.blocks.push(block),
                None => open.children.push(block),
            }
        }
    }

    fn finish(&mut self, mut open: Open) {
        self.close_sections(&mut open, 0, self.closing);
        let Open {
            kind,
            attr,
            start,
            children,
            ..
        } = open;
        let block_kind = match kind {
            Kind::Document => return,
            Kind::BlockQuote => BlockKind::BlockQuote(children),
            Kind::Div { .. } => {
                self.pending_attr = Attr::default();
                BlockKind::Div(children)
            }
            Kind::ListItem { checked, empty, .. } => {
                if let Some(list) = match &mut self.stack.last_mut().expect("open").kind {
                    Kind::List(runs) => runs.last_mut(),
                    _ => None,
                } {
                    list.items.push(Item {
                        blocks: children,
                        empty,
                        checked,
                    });
                }
                return;
            }
            Kind::List(mut runs) => {
                if let Some(run) = runs.last_mut() {
                    run.source_pos.end = self.closing;
                }
                for run in runs {
                    self.push_child(Block {
                        attr: attr.clone(),
                        source_pos: self.source_positions.then_some(run.source_pos),
                        kind: finish_list(run),
                    });
                }
                return;
            }
            Kind::Footnote { label, .. } => {
                self.footnotes.insert(label, children);
                return;
            }
            Kind::Reference { label, url, .. } => {
                self.references
                    .insert(inlines::normalize_label(&label), (url, attr));
                return;
            }
            Kind::Para(lines) => BlockKind::Para(self.inlines(&trim_lines(lines))),
            Kind::Attributes { lines, .. } => {
                let attr = self.take_child_attr(None);
                let kind = BlockKind::Para(self.inlines(&trim_lines(lines)));
                self.push_child(Block {
                    attr,
                    source_pos: self.range_from(start),
                    kind,
                });
                return;
            }
            Kind::Heading {
                level,
                lines,
                sections_end,
            } => {
                let blank = lines
                    .iter()
                    .rposition(|line| !line.text.trim_matches(is_space).is_empty())
                    .map_or(0, |last| lines.len() - 1 - last);
                let mut lines = trim_lines(lines);
                if let Some(last) = lines.last_mut() {
                    // Only a code span that is still open shows these lines.
                    last.text.extend(std::iter::repeat_n('\n', blank));
                }
                let mut content = self.inlines(&lines);
                while content
                    .last()
                    .is_some_and(|node| node.kind == InlineKind::SoftBreak && node.attr.is_empty())
                {
                    content.pop();
                }
                let mut parent = self.stack.pop().expect("open");
                self.close_sections(&mut parent, level, sections_end);
                parent.sections.push(Section {
                    level,
                    attr,
                    start,
                    blocks: vec![Block {
                        attr: Attr::default(),
                        source_pos: self.range_from(start),
                        kind: BlockKind::Heading(level, content),
                    }],
                });
                self.stack.push(parent);
                return;
            }
            Kind::Code { info, text, .. } => match info.strip_prefix('=') {
                Some(format) => BlockKind::RawBlock {
                    format: format.to_owned(),
                    text,
                },
                None => BlockKind::CodeBlock {
                    language: info,
                    text,
                },
            },
            Kind::Table(table) => {
                self.open_table = self.on_blank_line;
                BlockKind::Table {
                    caption: None,
                    rows: table.rows,
                }
            }
            Kind::Caption => {
                let closing = self.closing;
                let parent = self.stack.last_mut().expect("open");
                if let Some(Block {
                    kind: BlockKind::Table { caption: slot, .. },
                    source_pos: table_pos,
                    ..
                }) = parent.last_block_mut()
                {
                    self.open_table = self.on_blank_line;
                    if let Some(table_pos) = table_pos {
                        table_pos.end = closing;
                    }
                    *slot = Some(children);
                }
                return;
            }
        };
        self.push_child(Block {
            attr,
            source_pos: self.range_from(start),
            kind: block_kind,
        });
    }

    fn push_child(&mut self, block: Block) {
        if let Some(parent) = self.stack.last_mut() {
            match parent.sections.last_mut() {
                Some(section) => section.blocks.push(block),
                None => parent.children.push(block),
            }
        }
    }

    fn unique_id(&self, base: &str) -> String {
        if !self.used_ids.contains(base) {
            return base.to_owned();
        }
        (1..)
            .map(|n| format!("{base}-{n}"))
            .find(|candidate| !self.used_ids.contains(candidate))
            .expect("an unused identifier exists")
    }
}

/// The reference's heading identifier: symbols become spaces, then the words
/// are joined with `-` (`sec` when nothing remains).
pub(in crate::djot) fn identifier(text: &str) -> String {
    let replaced: String = text
        .chars()
        .map(|ch| {
            if "][~!@#$%^&*(){}`,.<>\\|=+/".contains(ch) {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let words: Vec<&str> = replaced.split_whitespace().collect();
    if words.is_empty() {
        "sec".to_owned()
    } else {
        words.join("-")
    }
}

fn finish_list(list: ListState) -> BlockKind {
    let kind = match &list.marker {
        Marker::Bullet(_) => ListKind::Bullet,
        Marker::Task(_, _) => ListKind::Task(list.items.iter().map(|item| item.checked).collect()),
        Marker::Definition => ListKind::Definition,
        Marker::Ordered { delim, text, .. } => {
            let style = list
                .styles
                .first()
                .copied()
                .unwrap_or(OrderedStyle::Decimal);
            ListKind::Ordered {
                style,
                delim: *delim,
                start: ordered_value(style, text),
            }
        }
    };
    BlockKind::List {
        kind,
        tight: !list.loose,
        items: list.items.into_iter().map(|item| item.blocks).collect(),
    }
}
