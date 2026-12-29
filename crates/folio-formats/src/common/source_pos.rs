//! Source ranges for the `sourcepos` extension.
//!
//! A block has one start on each line that it takes part in, and each start
//! reaches to the beginning of the next line. Ranges that touch are one range,
//! so a block has several only where a container's marks or indentation stand
//! between its lines. Inline ranges are cut at the same places.
use crate::tiki::identifiers::{is_alpha_num, is_mark};
use folio_core::model::{Attr, Block, Inline};

/// Columns count a preserved tab up to this stop, whatever `--tab-stop` says.
const TAB_STOP: u32 = 4;
const DATA_POS: &str = "data-pos";

/// A line and a column, both from 1. Lines are counted through all inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Point {
    pub line: u32,
    pub column: u32,
}

impl Point {
    /// The place after `text`, which holds no line end.
    pub(super) fn after(self, text: &str) -> Self {
        text.chars().fold(self, Self::after_char)
    }

    fn after_char(self, ch: char) -> Self {
        let width = if ch == '\t' {
            TAB_STOP - (self.column - 1) % TAB_STOP
        } else {
            1
        };
        Self {
            column: self.column + width,
            ..self
        }
    }

    fn next_line(self) -> Self {
        Self {
            line: self.line + 1,
            column: 1,
        }
    }
}

/// Where a block and its text come from.
#[derive(Clone, Debug, Default)]
pub(super) struct BlockSource {
    /// The place on each line at which the block begins or goes on.
    pub starts: Vec<Point>,
    /// The offset in the block's text of each source line, and its place.
    pub lines: Vec<(usize, Point)>,
    /// How many bytes were cut from the start of the text afterwards.
    pub removed: usize,
    /// The lines of a table that hold cells: the header, then the body rows.
    pub rows: Vec<(Point, String)>,
}

/// The inputs that form the text, for the names in the ranges.
#[derive(Clone, Debug, Default)]
pub(super) struct SourceNames {
    /// Lines of the text before the first parsed one, such as a YAML block.
    pub skipped_lines: usize,
    /// The first line of each input, from 0, and its name if it has one.
    pub inputs: Vec<(usize, String)>,
}

impl SourceNames {
    /// The number of the input that holds a point, and the point in that input.
    fn locate(&self, point: Point) -> (usize, Point) {
        let (input, line) = self.line(point.line as usize);
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        (input, Point { line, ..point })
    }

    /// The number of the input that holds a line, and the line in that input.
    pub fn line(&self, line: usize) -> (usize, usize) {
        let line = line + self.skipped_lines;
        let input = self
            .inputs
            .partition_point(|(first_line, _)| *first_line < line)
            .saturating_sub(1);
        let first_line = self.inputs.get(input).map_or(0, |(line, _)| *line);
        (input, line - first_line)
    }

    fn format(&self, ranges: &[(Point, Point)]) -> String {
        let mut joined: Vec<(usize, Point, Point)> = Vec::new();
        for (start, end) in ranges {
            let (input, local) = self.locate(*start);
            let end = Point {
                line: local.line + (end.line - start.line),
                ..*end
            };
            match joined.last_mut() {
                Some((last_input, _, last_end)) if *last_input == input && *last_end == local => {
                    *last_end = end;
                }
                _ => joined.push((input, local, end)),
            }
        }
        let mut text = String::new();
        let mut named = "";
        for (index, (input, start, end)) in joined.iter().enumerate() {
            if index > 0 {
                text.push(';');
            }
            let name = self.inputs.get(*input).map_or("", |(_, name)| name);
            if name != named {
                text.push_str(name);
                text.push('@');
                named = name;
            }
            text.push_str(&format!(
                "{}:{}-{}:{}",
                start.line, start.column, end.line, end.column
            ));
        }
        text
    }

    /// Record a block's range: headings, code, tables and divs hold it
    /// themselves, anything else gets a `wrapper` div.
    pub(super) fn ranged_block(&self, block: Block, source: &BlockSource) -> Block {
        let ranges: Vec<_> = source
            .starts
            .iter()
            .map(|start| (*start, start.next_line()))
            .collect();
        let position = (DATA_POS.to_owned(), self.format(&ranges));
        match block {
            Block::Header(level, mut attr, inlines) => {
                attr.key_values.push(position);
                Block::Header(level, attr, inlines)
            }
            Block::CodeBlock(mut attr, text) => {
                attr.key_values.insert(0, position);
                Block::CodeBlock(attr, text)
            }
            Block::Div(mut attr, blocks) => {
                attr.key_values.insert(0, position);
                Block::Div(attr, blocks)
            }
            Block::Table(mut table) => {
                table.attr.key_values.insert(0, position);
                Block::Table(table)
            }
            block => Block::Div(wrapper(position), vec![block]),
        }
    }
}

fn wrapper(position: (String, String)) -> Attr {
    Attr {
        key_values: vec![("wrapper".into(), "1".into()), position],
        ..Attr::empty()
    }
}

/// The source place of every byte of one inline text.
#[derive(Clone, Debug)]
pub(super) struct Places<'a> {
    names: &'a SourceNames,
    points: Vec<Point>,
    /// Each line end in the text, and the first text after it.
    line_ends: Vec<(usize, usize)>,
    /// Offset of the parsed text in the text that the points describe.
    pub base: usize,
}

impl<'a> Places<'a> {
    /// The places of a block's text.
    pub(super) fn of_block(names: &'a SourceNames, source: &BlockSource, text: &str) -> Self {
        let mut lines = source.lines.iter().peekable();
        let mut point = Point { line: 1, column: 1 };
        while let Some((offset, start)) = lines.next_if(|(offset, _)| *offset <= source.removed) {
            // A cut that ends inside a line took blanks from its start.
            let blanks = u32::try_from(source.removed - offset).unwrap_or(0);
            point = Point {
                column: start.column + blanks,
                ..*start
            };
        }
        let mut points = Vec::with_capacity(text.len() + 1);
        for (offset, ch) in text.char_indices() {
            if let Some((_, start)) = lines.next_if(|(at, _)| *at <= offset + source.removed) {
                point = *start;
            }
            points.extend(std::iter::repeat_n(point, ch.len_utf8()));
            point = point.after_char(ch);
        }
        points.push(point);
        Self::new(names, points, text)
    }

    /// The places of a table cell: `raw` starts at `start`, and each `\|` in
    /// it stands for the bar.
    pub(super) fn of_cell(names: &'a SourceNames, start: Point, raw: &str) -> Self {
        let mut points = Vec::with_capacity(raw.len() + 1);
        let mut point = start;
        let mut chars = raw.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch != '\\' || chars.peek() != Some(&'|') {
                points.extend(std::iter::repeat_n(point, ch.len_utf8()));
            }
            point = point.after_char(ch);
        }
        points.push(point);
        Self::new(names, points, "")
    }

    fn new(names: &'a SourceNames, points: Vec<Point>, text: &str) -> Self {
        let line_ends = text
            .match_indices('\n')
            .map(|(at, _)| {
                let rest = &text[at + 1..];
                let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                (at, at + 1 + blanks)
            })
            .collect();
        Self {
            names,
            points,
            line_ends,
            base: 0,
        }
    }

    fn format(&self, start: usize, end: usize) -> String {
        let (mut start, end) = (start + self.base, end + self.base);
        let mut ranges = Vec::new();
        let first = self.line_ends.partition_point(|(at, _)| *at < start);
        for (at, next) in &self.line_ends[first..] {
            if *at >= end {
                break;
            }
            if self.points[*next] != self.points[*at].next_line() {
                ranges.push((self.points[start], self.points[*at]));
                start = *next;
            }
        }
        ranges.push((self.points[start], self.points[end]));
        self.names.format(&ranges)
    }

    /// Record an inline's range: code, links, images and spans hold it
    /// themselves, anything else gets a `wrapper` span.
    pub(super) fn ranged(&self, inline: Inline, start: usize, end: usize) -> Inline {
        let position = (DATA_POS.to_owned(), self.format(start, end));
        match inline {
            Inline::Code(mut attr, text) => {
                attr.key_values.insert(0, position);
                Inline::Code(attr, text)
            }
            Inline::Link(mut attr, inlines, target) => {
                attr.key_values.insert(0, position);
                Inline::Link(attr, inlines, target)
            }
            Inline::Image(mut attr, inlines, target) => {
                attr.key_values.insert(0, position);
                Inline::Image(attr, inlines, target)
            }
            Inline::Span(mut attr, inlines) => {
                attr.key_values.insert(0, position);
                Inline::Span(attr, inlines)
            }
            inline => Inline::Span(wrapper(position), vec![inline]),
        }
    }

    /// A text token's inlines in one `wrapper` span.
    pub(super) fn ranged_text(&self, inlines: Vec<Inline>, start: usize, end: usize) -> Inline {
        let position = (DATA_POS.to_owned(), self.format(start, end));
        Inline::Span(wrapper(position), inlines)
    }
}

/// A line end is a token without a range.
pub(super) fn unranged(inline: Inline) -> Inline {
    Inline::Span(wrapper((DATA_POS.to_owned(), String::new())), vec![inline])
}

/// The length of the token at the start of `text`: a word, a run of spaces, a
/// tab or one symbol.
pub(super) fn token_length(text: &str) -> usize {
    let Some(first) = text.chars().next() else {
        return 0;
    };
    let run = |accepts: &dyn Fn(char) -> bool| text.find(|ch| !accepts(ch)).unwrap_or(text.len());
    if first == ' ' {
        run(&|ch| ch == ' ')
    } else if is_word(first) {
        run(&is_word)
    } else {
        first.len_utf8()
    }
}

/// Letters, digits and the marks on them form words.
pub(super) fn is_word(ch: char) -> bool {
    is_alpha_num(ch) || is_mark(ch)
}
