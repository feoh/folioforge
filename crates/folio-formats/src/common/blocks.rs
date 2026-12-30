//! CommonMark block structure: the spec's two-phase container/leaf algorithm.
//!
//! Lines are matched against open containers, new block starts are opened, and the
//! remaining text is appended to the innermost leaf. Inline content is kept as raw
//! text here and parsed only after every link reference definition is known.
use super::Extensions;
use super::attributes::{
    append_attributes, drop_repeated_classes, parse_attributes, parse_raw_attribute,
};
use super::scan::{
    LinkRefDefinition, footnote_label, normalize_label, parse_link_reference_definition,
};
use super::source_pos::{BlockSource, Point, SourceNames};
use folio_core::model::{Alignment, Attr, ListNumberDelimiter, ListNumberStyle};
use std::collections::HashMap;
use std::ops::Range;

const CODE_INDENT: usize = 4;
/// What a blank line consists of. Other spaces, such as a no-break space, are
/// text.
const BLANK: [char; 4] = [' ', '\t', '\n', '\r'];
/// Tabs that `--tab-stop` did not expand reach the next multiple of this.
const TAB_STOP: usize = 4;
/// Deeper block nesting is rejected so conversion cannot exhaust the stack.
pub(super) const MAX_BLOCK_DEPTH: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ListKind {
    Bullet(u8),
    Ordered(ListNumberStyle, ListNumberDelimiter),
}

#[derive(Clone, Debug)]
pub(super) struct ListData {
    pub kind: ListKind,
    pub start: u64,
    pub task: bool,
    pub tight: bool,
    marker_offset: usize,
    padding: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    Document,
    BlockQuote,
    Alert(AlertKind),
    List(ListData),
    /// A list item; `Some(checked)` marks a GFM task-list item.
    Item(ListData, Option<bool>),
    FootnoteDefinition(String),
    /// A `definition_lists` list; children alternate terms and definitions.
    DefinitionList,
    /// A definition list term (closed paragraph text).
    DefinitionTerm,
    /// One `: definition`: content column relative to its marker, and whether it is
    /// tight (no blank line between it and its term).
    Definition(usize, bool),
    /// An `attributes` line that applies to the next sibling block.
    AttributeBlock(Attr),
    /// A `fenced_divs` container: colon count, opener indentation and attributes.
    FencedDiv(usize, usize, Attr),
    Paragraph,
    /// A paragraph of link reference definitions only, which has no output but
    /// counts when a list is found loose.
    ReferenceDefinitions,
    Heading(u8),
    ThematicBreak,
    CodeBlock(CodeFence),
    HtmlBlock(u8),
    Table(TableData),
}

#[derive(Clone, Debug)]
pub(super) struct CodeFence {
    /// `None` for indented code blocks.
    pub fence: Option<(u8, usize, usize)>,
    pub info: String,
}

#[derive(Clone, Debug)]
pub(super) struct TableData {
    pub alignments: Vec<Alignment>,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug)]
pub(super) struct Node {
    pub kind: Kind,
    pub children: Vec<usize>,
    pub content: String,
    parent: Option<usize>,
    open: bool,
    last_line_blank: bool,
    start_line: usize,
    /// Number of text lines added; GFM table headers must be a paragraph's only line.
    line_count: usize,
    depth: usize,
    /// A list item in which a loose definition list (term before a blank line)
    /// formed: Pandoc makes its list loose and accepts no further item content.
    loose_content: bool,
    /// The blank lines of a list item and the one that ends a list, by their
    /// numbers in their input. Kept when there are several inputs.
    blank_lines: Vec<usize>,
    /// What the blank lines of a list item tell that ends in a later input.
    blanks_across_inputs: Option<ItemBlanks>,
    /// The text after a task marker, which holds no link reference definitions
    /// and heads no table.
    task_text: bool,
    /// Kept for the `sourcepos` extension only.
    pub source: Option<Box<BlockSource>>,
}

#[derive(Clone, Copy, Debug)]
struct ItemBlanks {
    inside: bool,
    at_end: bool,
}

pub(super) struct BlockTree {
    pub nodes: Vec<Node>,
    pub references: HashMap<String, LinkRefDefinition>,
    pub depth_exceeded: bool,
}

impl BlockTree {
    pub const ROOT: usize = 0;
}

struct Parser<'e> {
    ext: &'e Extensions,
    names: &'e SourceNames,
    nodes: Vec<Node>,
    references: HashMap<String, LinkRefDefinition>,
    tip: usize,
    source: &'e str,
    line: Vec<u8>,
    line_number: usize,
    /// Where this line ends in the source.
    line_end: usize,
    /// Attributes that go on in the lines below are read up to here.
    read_until: usize,
    /// All lines are read, and only open blocks are left to close.
    is_at_end: bool,
    offset: usize,
    column: usize,
    first_nonspace: usize,
    first_nonspace_column: usize,
    indent: usize,
    blank: bool,
    partially_consumed_tab: bool,
    depth_exceeded: bool,
    /// The line before is a task marker without text, which takes a blank line
    /// after it along.
    after_empty_task: bool,
    /// The open blocks that go on in this line, for `sourcepos`.
    continued: Vec<usize>,
}

pub(super) fn parse_blocks<'e>(
    source: &'e str,
    ext: &'e Extensions,
    names: &'e SourceNames,
) -> BlockTree {
    let mut parser = Parser {
        ext,
        names,
        nodes: vec![Node::new(Kind::Document, None, 0, 0)],
        references: HashMap::new(),
        tip: BlockTree::ROOT,
        source,
        line: Vec::new(),
        line_number: 0,
        line_end: 0,
        read_until: 0,
        is_at_end: false,
        offset: 0,
        column: 0,
        first_nonspace: 0,
        first_nonspace_column: 0,
        indent: 0,
        blank: false,
        partially_consumed_tab: false,
        depth_exceeded: false,
        after_empty_task: false,
        continued: Vec::new(),
    };
    for line in split_lines(source) {
        if line.start < parser.read_until {
            parser.line_number += 1;
            continue;
        }
        parser.line_end = line.end;
        parser.process_line(&source[line]);
        if parser.depth_exceeded {
            break;
        }
    }
    // Pandoc's CommonMark reader sees one more (empty) line after the final newline,
    // so unclosed fenced code and HTML blocks keep a trailing line ending.
    if source.ends_with('\n') {
        parser.line_end = source.len();
        parser.process_line("");
    }
    parser.is_at_end = true;
    while parser.tip != BlockTree::ROOT {
        parser.tip = parser.finalize(parser.tip);
    }
    parser.finalize(BlockTree::ROOT);
    BlockTree {
        nodes: parser.nodes,
        references: parser.references,
        depth_exceeded: parser.depth_exceeded,
    }
}

/// Split on LF, CR or CRLF; a final line terminator does not start another line.
fn split_lines(source: &str) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let bytes = source.as_bytes();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => {
                lines.push(start..index);
                start = index + 1;
            }
            b'\r' => {
                lines.push(start..index);
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    if start < bytes.len() {
        lines.push(start..source.len());
    }
    lines
}

impl Node {
    fn new(kind: Kind, parent: Option<usize>, start_line: usize, depth: usize) -> Self {
        Self {
            kind,
            children: Vec::new(),
            content: String::new(),
            parent,
            open: true,
            last_line_blank: false,
            start_line,
            line_count: 0,
            depth,
            loose_content: false,
            blank_lines: Vec::new(),
            blanks_across_inputs: None,
            task_text: false,
            source: None,
        }
    }
}

fn can_contain(parent: &Kind, child: &Kind) -> bool {
    match parent {
        Kind::Document
        | Kind::BlockQuote
        | Kind::Alert(_)
        | Kind::Item(..)
        | Kind::FootnoteDefinition(_)
        | Kind::FencedDiv(..)
        | Kind::Definition(..) => !matches!(child, Kind::Item(..)),
        Kind::DefinitionList => matches!(child, Kind::DefinitionTerm | Kind::Definition(..)),
        Kind::List(_) => matches!(child, Kind::Item(..)),
        _ => false,
    }
}

fn accepts_lines(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Paragraph | Kind::Heading(_) | Kind::CodeBlock(_) | Kind::HtmlBlock(_)
    )
}

impl Parser<'_> {
    fn peek(&self, index: usize) -> u8 {
        self.line.get(index).copied().unwrap_or(b'\n')
    }

    fn find_first_nonspace(&mut self) {
        let mut chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
        self.first_nonspace = self.offset;
        self.first_nonspace_column = self.column;
        loop {
            match self.line.get(self.first_nonspace) {
                Some(b' ') => {
                    self.first_nonspace += 1;
                    self.first_nonspace_column += 1;
                    chars_to_tab -= 1;
                    if chars_to_tab == 0 {
                        chars_to_tab = TAB_STOP;
                    }
                }
                Some(b'\t') => {
                    self.first_nonspace += 1;
                    self.first_nonspace_column += chars_to_tab;
                    chars_to_tab = TAB_STOP;
                }
                _ => break,
            }
        }
        self.indent = self.first_nonspace_column - self.column;
        self.blank = self.first_nonspace >= self.line.len();
    }

    fn advance_offset(&mut self, mut count: usize, columns: bool) {
        while count > 0 && self.offset < self.line.len() {
            if self.line[self.offset] == b'\t' {
                let chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
                if columns {
                    self.partially_consumed_tab = chars_to_tab > count;
                    let advance = count.min(chars_to_tab);
                    self.column += advance;
                    if !self.partially_consumed_tab {
                        self.offset += 1;
                    }
                    count -= advance;
                } else {
                    self.partially_consumed_tab = false;
                    self.column += chars_to_tab;
                    self.offset += 1;
                    count -= 1;
                }
            } else {
                self.partially_consumed_tab = false;
                self.offset += 1;
                self.column += 1;
                count -= 1;
            }
        }
    }

    fn advance_to_first_nonspace(&mut self) {
        self.advance_offset(self.first_nonspace - self.offset, false);
    }

    fn advance_to_end(&mut self) {
        self.offset = self.line.len();
        self.partially_consumed_tab = false;
    }

    fn rest(&self) -> &[u8] {
        &self.line[self.offset.min(self.line.len())..]
    }

    /// Read attributes with `parse` from `offset` of this line on. They can go
    /// on in the lines below, whose marks of quotations and lists Pandoc takes
    /// for a part of them.
    fn read_attributes<T>(
        &mut self,
        offset: usize,
        parse: impl FnOnce(&str) -> Option<(T, usize)>,
    ) -> Option<T> {
        let rest = &self.line[offset.min(self.line.len())..];
        if !rest.starts_with(b"{") && !rest.starts_with(b":::") {
            return None;
        }
        // The line differs from its source where that has a NUL.
        if !self.source.as_bytes()[..self.line_end].ends_with(rest) {
            return parse(std::str::from_utf8(rest).ok()?).map(|(read, _)| read);
        }
        let start = self.line_end - rest.len();
        let (read, length) = parse(&self.source[start..])?;
        self.read_until = start + length;
        Some(read)
    }

    /// The source place of an offset in this line.
    fn point_at(&self, offset: usize) -> Point {
        let before = String::from_utf8_lossy(&self.line[..offset.min(self.line.len())]);
        let start = Point {
            line: u32::try_from(self.line_number).unwrap_or(u32::MAX),
            column: 1,
        };
        let mut point = start.after(&before);
        if self.partially_consumed_tab && offset == self.offset {
            point.column = u32::try_from(self.column + 1).unwrap_or(u32::MAX);
        }
        point
    }

    /// Record that a block starts at `offset` of this line.
    fn mark_start(&mut self, node: usize, offset: usize) {
        if self.ext.sourcepos {
            let point = self.point_at(offset);
            let source = self.nodes[node].source.get_or_insert_default();
            source.starts.push(point);
        }
    }

    /// Record that an open block goes on at `offset` of this line.
    fn mark_continued(&mut self, node: usize, offset: usize) {
        if self.ext.sourcepos {
            self.mark_start(node, offset);
            self.continued.push(node);
        }
    }

    /// Record that a paragraph's second line, which stands before the
    /// paragraph's own lines in the range, made it a heading or a table.
    fn mark_underline(&mut self, node: usize) {
        if self.ext.sourcepos {
            let point = self.point_at(self.first_nonspace);
            let source = self.nodes[node].source.get_or_insert_default();
            source.starts.insert(0, point);
        }
    }

    /// A lazy line continues every open block after the marks that it has, also
    /// the blocks of those marks.
    fn mark_lazy_line(&mut self) {
        if !self.ext.sourcepos {
            return;
        }
        for node in std::mem::take(&mut self.continued) {
            if let Some(source) = &mut self.nodes[node].source {
                source.starts.pop();
            }
        }
        let mut open = Some(self.tip);
        while let Some(node) = open {
            self.mark_start(node, self.offset);
            open = self.nodes[node].parent;
        }
    }

    /// Record where text that starts at `offset` of this line comes from.
    fn mark_text(&mut self, node: usize, offset: usize) {
        if self.ext.sourcepos {
            let point = self.point_at(offset);
            let node = &mut self.nodes[node];
            let source = node.source.get_or_insert_default();
            source.lines.push((node.content.len(), point));
        }
    }

    fn add_line(&mut self, node: usize) {
        if matches!(self.nodes[node].kind, Kind::Paragraph) {
            self.mark_text(node, self.offset);
        }
        let mut text = String::new();
        if self.partially_consumed_tab {
            self.offset += 1;
            let chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
            text.extend(std::iter::repeat_n(' ', chars_to_tab));
        }
        text.push_str(&String::from_utf8_lossy(self.rest()));
        text.push('\n');
        let node = &mut self.nodes[node];
        node.content.push_str(&text);
        node.line_count += 1;
    }

    fn add_child(&mut self, mut parent: usize, kind: Kind) -> usize {
        while !can_contain(&self.nodes[parent].kind, &kind) {
            parent = self.finalize(parent);
        }
        let index = self.nodes.len();
        let depth = self.nodes[parent].depth + 1;
        self.depth_exceeded |= depth > MAX_BLOCK_DEPTH;
        self.nodes
            .push(Node::new(kind, Some(parent), self.line_number, depth));
        self.nodes[parent].children.push(index);
        index
    }

    fn last_open_child(&self, node: usize) -> Option<usize> {
        self.nodes[node]
            .children
            .last()
            .copied()
            .filter(|child| self.nodes[*child].open)
    }

    fn process_line(&mut self, line: &str) {
        self.line = line.replace('\0', "\u{fffd}").into_bytes();
        self.line_number += 1;
        if std::mem::take(&mut self.after_empty_task) && line.trim_matches([' ', '\t']).is_empty() {
            return;
        }
        self.offset = 0;
        self.column = 0;
        self.blank = false;
        self.partially_consumed_tab = false;
        self.continued.clear();

        let Some((mut container, all_matched)) = self.check_open_blocks() else {
            return;
        };
        let mut last_matched = container;
        let maybe_lazy = matches!(self.nodes[self.tip].kind, Kind::Paragraph);
        if !self.open_new_blocks(&mut container, &mut last_matched, all_matched, maybe_lazy) {
            return;
        }
        self.add_text(container, last_matched);
    }

    /// Returns `None` when a container consumed the whole line (closing fence, table row).
    fn check_open_blocks(&mut self) -> Option<(usize, bool)> {
        let mut container = BlockTree::ROOT;
        while let Some(child) = self.last_open_child(container) {
            container = child;
            self.find_first_nonspace();
            let matched = match &self.nodes[container].kind {
                Kind::BlockQuote | Kind::Alert(_) => {
                    if self.indent < CODE_INDENT && self.peek(self.first_nonspace) == b'>' {
                        self.mark_continued(container, self.first_nonspace);
                        self.advance_offset(self.indent + 1, true);
                        if matches!(self.peek(self.offset), b' ' | b'\t') {
                            self.advance_offset(1, true);
                        }
                        true
                    } else {
                        false
                    }
                }
                Kind::Item(data, _) => {
                    let width = data.marker_offset + data.padding;
                    // Pandoc accepts no further non-blank lines into an item once a
                    // loose definition list formed in it (lazy continuation aside).
                    if self.indent >= width && !self.nodes[container].loose_content {
                        self.advance_offset(width, true);
                        true
                    } else {
                        self.blank && !self.nodes[container].children.is_empty()
                    }
                }
                Kind::FencedDiv(fence, indent, _) => {
                    let (fence, indent) = (*fence, *indent);
                    if self.indent < CODE_INDENT
                        && let Some(close) = closing_div_fence(&self.line[self.first_nonspace..])
                        && close >= fence
                        && !self.has_open_div_at_most(container, close)
                    {
                        self.mark_continued(container, self.first_nonspace);
                        while self.tip != container {
                            self.tip = self.finalize(self.tip);
                        }
                        self.tip = self.finalize(container);
                        return None;
                    }
                    self.mark_continued(container, self.offset);
                    let mut remaining = indent;
                    while remaining > 0 && self.peek(self.offset) == b' ' {
                        self.advance_offset(1, true);
                        remaining -= 1;
                    }
                    true
                }
                Kind::FootnoteDefinition(_) => {
                    if self.indent >= CODE_INDENT {
                        self.advance_offset(CODE_INDENT, true);
                        true
                    } else if self.blank {
                        self.advance_to_first_nonspace();
                        true
                    } else {
                        false
                    }
                }
                Kind::CodeBlock(CodeFence {
                    fence: Some((fence_char, fence_len, fence_offset)),
                    ..
                }) => {
                    let (fence_char, fence_len, fence_offset) =
                        (*fence_char, *fence_len, *fence_offset);
                    if self.indent < CODE_INDENT
                        && closing_fence(&self.line[self.first_nonspace..], fence_char, fence_len)
                    {
                        self.mark_continued(container, self.first_nonspace);
                        self.tip = self.finalize(container);
                        return None;
                    }
                    self.mark_continued(container, self.offset);
                    let mut remaining = fence_offset;
                    while remaining > 0 && self.peek(self.offset) == b' ' {
                        self.advance_offset(1, true);
                        remaining -= 1;
                    }
                    true
                }
                Kind::CodeBlock(CodeFence { fence: None, .. }) => {
                    if self.indent >= CODE_INDENT {
                        self.advance_offset(CODE_INDENT, true);
                        self.mark_continued(container, self.offset);
                        true
                    } else if self.blank {
                        self.advance_to_first_nonspace();
                        self.mark_continued(container, self.offset);
                        true
                    } else {
                        false
                    }
                }
                Kind::HtmlBlock(kind) => {
                    let matched = !(self.blank && matches!(kind, 6 | 7));
                    if matched {
                        self.mark_continued(container, self.offset);
                    }
                    matched
                }
                Kind::Paragraph => {
                    if !self.blank {
                        self.mark_continued(container, self.first_nonspace);
                    }
                    !self.blank
                }
                Kind::Table(_) => {
                    if !self.blank && contains_unescaped_pipe(self.rest()) {
                        self.mark_continued(container, self.first_nonspace);
                        let row = String::from_utf8_lossy(self.rest()).into_owned();
                        let start = self.point_at(self.offset);
                        if let Some(source) = &mut self.nodes[container].source {
                            source.rows.push((start, row.clone()));
                        }
                        if let Kind::Table(table) = &mut self.nodes[container].kind {
                            table.rows.push(split_table_row(&row));
                        }
                        return None;
                    }
                    false
                }
                Kind::List(_) | Kind::DefinitionList => {
                    self.mark_continued(container, self.offset);
                    true
                }
                Kind::Definition(padding, _) => {
                    let padding = *padding;
                    if self.indent >= padding {
                        self.advance_offset(padding, true);
                        true
                    } else if self.blank {
                        self.advance_to_first_nonspace();
                        true
                    } else {
                        false
                    }
                }
                Kind::AttributeBlock(_) => {
                    // Consecutive attribute lines accumulate into one block.
                    if self.indent < CODE_INDENT
                        && let Some(added) =
                            self.read_attributes(self.first_nonspace, attribute_line)
                    {
                        if let Kind::AttributeBlock(attr) = &mut self.nodes[container].kind {
                            append_attributes(attr, added);
                            drop_repeated_classes(attr);
                        }
                        return None;
                    }
                    false
                }
                Kind::Document
                | Kind::Heading(_)
                | Kind::ReferenceDefinitions
                | Kind::ThematicBreak
                | Kind::DefinitionTerm => false,
            };
            if !matched {
                let parent = self.nodes[container].parent.unwrap_or(BlockTree::ROOT);
                return Some((parent, false));
            }
        }
        Some((container, true))
    }

    /// Returns `false` when the line was consumed while opening blocks.
    fn open_new_blocks(
        &mut self,
        container: &mut usize,
        last_matched: &mut usize,
        all_matched: bool,
        mut maybe_lazy: bool,
    ) -> bool {
        while !matches!(
            self.nodes[*container].kind,
            Kind::CodeBlock(_) | Kind::HtmlBlock(_)
        ) {
            self.find_first_nonspace();
            let indented = self.indent >= CODE_INDENT;
            let first = self.peek(self.first_nonspace);
            let rest_from_nonspace = self.line[self.first_nonspace.min(self.line.len())..].to_vec();

            if !indented
                && self.ext.pipe_tables
                && all_matched
                && self.try_table_delimiter(*container, &rest_from_nonspace)
            {
                return false;
            }

            if !indented && first == b'>' {
                self.advance_offset(self.first_nonspace + 1 - self.offset, false);
                if matches!(self.peek(self.offset), b' ' | b'\t') {
                    self.advance_offset(1, true);
                }
                let alert = if self.ext.alerts {
                    alert_marker(self.rest())
                } else {
                    None
                };
                match alert {
                    Some(alert) => {
                        *container = self.add_child(*container, Kind::Alert(alert));
                        self.advance_to_end();
                    }
                    None => *container = self.add_child(*container, Kind::BlockQuote),
                }
                self.mark_start(*container, self.first_nonspace);
            } else if let Some((level, text, start)) = (!indented)
                .then(|| atx_heading(&rest_from_nonspace))
                .flatten()
            {
                *container = self.add_child(*container, Kind::Heading(level));
                self.mark_start(*container, self.first_nonspace);
                self.mark_text(*container, self.first_nonspace + start);
                self.nodes[*container].content = text;
                self.advance_to_end();
            } else if let Some((fence_char, fence_len, info)) = (!indented)
                .then(|| opening_fence(&rest_from_nonspace))
                .flatten()
            {
                let fence_offset = self.first_nonspace - self.offset;
                let after_fence = &rest_from_nonspace[fence_len..];
                let spaces = after_fence
                    .iter()
                    .take_while(|byte| matches!(byte, b' ' | b'\t'));
                let info_offset = self.first_nonspace + fence_len + spaces.count();
                let raw = (self.ext.raw_attribute && info.starts_with('{'))
                    .then(|| self.read_attributes(info_offset, raw_attribute_line))
                    .flatten();
                let info = raw.map_or(info, |format| format!("{{={format}}}"));
                *container = self.add_child(
                    *container,
                    Kind::CodeBlock(CodeFence {
                        fence: Some((fence_char, fence_len, fence_offset)),
                        info,
                    }),
                );
                self.mark_start(*container, self.first_nonspace);
                self.advance_to_end();
            } else if let Some(kind) = (!indented)
                .then(|| {
                    html_block_start(
                        &rest_from_nonspace,
                        !matches!(self.nodes[*container].kind, Kind::Paragraph),
                    )
                })
                .flatten()
            {
                *container = self.add_child(*container, Kind::HtmlBlock(kind));
                self.mark_start(*container, self.offset);
            } else if let Some(level) = (!indented
                && matches!(self.nodes[*container].kind, Kind::Paragraph))
            .then(|| setext_underline(&rest_from_nonspace))
            .flatten()
                && self.resolve_reference_definitions(*container)
            {
                self.mark_underline(*container);
                let node = &mut self.nodes[*container];
                if let Some(source) = &mut node.source {
                    source.removed +=
                        node.content.len() - node.content.trim_start_matches(BLANK).len();
                }
                let content = self.nodes[*container]
                    .content
                    .trim_matches(BLANK)
                    .to_owned();
                self.nodes[*container].kind = Kind::Heading(level);
                self.nodes[*container].content = content;
                self.advance_to_end();
            } else if !indented
                && (all_matched || !matches!(self.nodes[*container].kind, Kind::Paragraph))
                && thematic_break(&rest_from_nonspace)
            {
                *container = self.add_child(*container, Kind::ThematicBreak);
                self.mark_start(*container, self.first_nonspace);
                self.advance_to_end();
            } else if let Some(attr) = (!indented
                && self.ext.attributes
                && !matches!(self.nodes[*container].kind, Kind::Paragraph))
            .then(|| self.read_attributes(self.first_nonspace, attribute_line))
            .flatten()
            {
                *container = self.add_child(*container, Kind::AttributeBlock(attr));
                self.advance_to_end();
            } else if let Some((fence, attr)) = (!indented && self.ext.fenced_divs)
                .then(|| self.read_attributes(self.first_nonspace, div_opener))
                .flatten()
            {
                let indent = self.indent;
                *container = self.add_child(*container, Kind::FencedDiv(fence, indent, attr));
                self.mark_start(*container, self.first_nonspace);
                self.advance_to_end();
            } else if (!indented && self.ext.definition_lists)
                && definition_marker(&rest_from_nonspace)
                && let Some(definition) = self.start_definition(*container, all_matched)
            {
                // The open term paragraph was the deepest matched block; it is now closed.
                if *last_matched == *container
                    && matches!(self.nodes[*container].kind, Kind::DefinitionTerm)
                {
                    *last_matched = definition;
                    self.tip = definition;
                }
                let marker_offset = self.indent;
                self.advance_offset(self.first_nonspace + 1 - self.offset, false);
                let saved = (self.offset, self.column, self.partially_consumed_tab);
                while self.column - saved.1 <= 4 && matches!(self.peek(self.offset), b' ' | b'\t') {
                    self.advance_offset(1, true);
                }
                let mut spaces = self.column - saved.1;
                if spaces > 4 || self.offset >= self.line.len() {
                    (self.offset, self.column, self.partially_consumed_tab) = saved;
                    if spaces > 0 {
                        self.advance_offset(1, true);
                    }
                    spaces = 1;
                }
                if let Kind::Definition(padding, _) = &mut self.nodes[definition].kind {
                    *padding = marker_offset + 1 + spaces;
                }
                *container = definition;
            } else if let Some((label, consumed)) = (!indented && self.ext.footnotes)
                .then(|| footnote_definition_start(&rest_from_nonspace))
                .flatten()
            {
                self.advance_offset(self.first_nonspace + consumed - self.offset, false);
                *container = self.add_child(*container, Kind::FootnoteDefinition(label));
            } else if let Some((mut data, marker_width)) = ((!indented
                || matches!(self.nodes[*container].kind, Kind::List(_)))
                && self.indent < CODE_INDENT)
                .then(|| {
                    let current = match &self.nodes[*container].kind {
                        Kind::List(data) if !data.task => Some(data.kind),
                        _ => None,
                    };
                    list_marker(
                        &rest_from_nonspace,
                        matches!(self.nodes[*container].kind, Kind::Paragraph),
                        self.ext.fancy_lists,
                        current,
                    )
                })
                .flatten()
            {
                self.advance_offset(self.first_nonspace + marker_width - self.offset, false);
                let saved = (self.offset, self.column, self.partially_consumed_tab);
                while self.column - saved.1 <= 5 && matches!(self.peek(self.offset), b' ' | b'\t') {
                    self.advance_offset(1, true);
                }
                let spaces = self.column - saved.1;
                if !(1..5).contains(&spaces) || self.offset >= self.line.len() {
                    data.padding = marker_width + 1;
                    (self.offset, self.column, self.partially_consumed_tab) = saved;
                    if spaces > 0 {
                        self.advance_offset(1, true);
                    }
                } else {
                    data.padding = marker_width + spaces;
                }
                data.marker_offset = self.indent;
                let after_paragraph = matches!(self.nodes[*container].kind, Kind::Paragraph);
                let checked = if self.ext.task_lists && matches!(data.kind, ListKind::Bullet(_)) {
                    // An item without text does not interrupt a paragraph.
                    task_marker(self.rest())
                        .filter(|_| !after_paragraph || !is_blank(&self.rest()[3..]))
                } else {
                    None
                };
                if checked.is_some() {
                    data.task = true;
                    self.advance_offset(3, false);
                }
                let continues_list = matches!(
                    &self.nodes[*container].kind,
                    Kind::List(existing) if existing.kind == data.kind && existing.task == data.task
                );
                if !continues_list {
                    *container = self.add_child(*container, Kind::List(data.clone()));
                    self.mark_start(*container, self.first_nonspace);
                }
                *container = self.add_child(*container, Kind::Item(data, checked));
                // Text after a task marker is always paragraph text, never a block start.
                if checked.is_some() {
                    self.find_first_nonspace();
                    self.after_empty_task = self.blank;
                    if !self.blank {
                        *container = self.add_child(*container, Kind::Paragraph);
                        self.nodes[*container].task_text = true;
                        self.mark_start(*container, self.offset);
                        self.advance_to_first_nonspace();
                    }
                }
            } else if indented && !maybe_lazy && !self.blank {
                self.advance_offset(CODE_INDENT, true);
                *container = self.add_child(
                    *container,
                    Kind::CodeBlock(CodeFence {
                        fence: None,
                        info: String::new(),
                    }),
                );
                self.mark_start(*container, self.offset);
            } else {
                break;
            }
            if accepts_lines(&self.nodes[*container].kind) {
                break;
            }
            maybe_lazy = false;
        }
        true
    }

    /// GFM pipe tables: a one-line paragraph followed by a matching delimiter row.
    fn try_table_delimiter(&mut self, container: usize, rest: &[u8]) -> bool {
        let node = &self.nodes[container];
        if !matches!(node.kind, Kind::Paragraph) || node.line_count != 1 || node.task_text {
            return false;
        }
        let header_line = node.content.trim_end_matches('\n');
        if !contains_unescaped_pipe(header_line.as_bytes()) {
            return false;
        }
        let Some(alignments) = delimiter_row(&String::from_utf8_lossy(rest)) else {
            return false;
        };
        let header = split_table_row(header_line);
        if header.len() != alignments.len() {
            return false;
        }
        self.mark_underline(container);
        let node = &mut self.nodes[container];
        if let Some(source) = &mut node.source
            && let Some((_, start)) = source.lines.first()
        {
            let header_line = node.content.trim_end_matches('\n');
            source.rows.push((*start, header_line.to_owned()));
        }
        self.nodes[container].kind = Kind::Table(TableData {
            alignments,
            header,
            rows: Vec::new(),
        });
        self.nodes[container].content.clear();
        true
    }

    fn add_text(&mut self, mut container: usize, last_matched: usize) {
        self.find_first_nonspace();
        if self.blank
            && let Some(last) = self.nodes[container].children.last().copied()
        {
            self.nodes[last].last_line_blank = true;
        }
        let node = &self.nodes[container];
        // Block quotes, headings, breaks and code never count as ending in a
        // blank line, nor does a list item opened on this (empty) line.
        let never_blank = matches!(
            node.kind,
            Kind::BlockQuote
                | Kind::Alert(_)
                | Kind::FencedDiv(..)
                | Kind::AttributeBlock(_)
                | Kind::Heading(_)
                | Kind::ThematicBreak
                | Kind::CodeBlock(_)
        );
        let empty_new_item = matches!(node.kind, Kind::Item(..))
            && node.children.is_empty()
            && node.start_line == self.line_number;
        let last_line_blank = self.blank && !never_blank && !empty_new_item;
        self.nodes[container].last_line_blank = last_line_blank;
        if self.blank && !empty_new_item && self.names.inputs.len() > 1 {
            // An item without text ends before a blank line that belongs to it.
            let item = match self.nodes[container].kind {
                Kind::Item(..) => Some(container),
                Kind::List(_) => self.nodes[container].children.last().copied(),
                _ => None,
            };
            if let Some(item) = item {
                let (_, line) = self.names.line(self.line_number);
                self.nodes[item].blank_lines.push(line);
            }
        }
        let mut ancestor = container;
        while let Some(parent) = self.nodes[ancestor].parent {
            self.nodes[parent].last_line_blank = false;
            ancestor = parent;
        }

        if self.tip != last_matched
            && container == last_matched
            && !self.blank
            && matches!(self.nodes[self.tip].kind, Kind::Paragraph)
        {
            self.mark_lazy_line();
            self.add_line(self.tip);
            return;
        }
        while self.tip != last_matched {
            self.tip = self.finalize(self.tip);
        }
        match &self.nodes[container].kind {
            Kind::CodeBlock(code) => {
                let opening_line =
                    code.fence.is_some() && self.nodes[container].start_line == self.line_number;
                if !opening_line {
                    self.add_line(container);
                }
            }
            Kind::HtmlBlock(kind) => {
                let kind = *kind;
                self.add_line(container);
                if html_block_ends(kind, &self.line[self.first_nonspace.min(self.line.len())..]) {
                    container = self.finalize(container);
                }
            }
            Kind::Heading(_) | Kind::ThematicBreak | Kind::Table(_) => {}
            _ if self.blank => {}
            Kind::Paragraph => self.add_line(container),
            _ => {
                container = self.add_child(container, Kind::Paragraph);
                self.mark_start(container, self.first_nonspace);
                self.advance_to_first_nonspace();
                self.add_line(container);
            }
        }
        self.tip = container;
    }

    /// Strip leading link reference definitions; returns whether text remains.
    fn resolve_reference_definitions(&mut self, paragraph: usize) -> bool {
        let content = std::mem::take(&mut self.nodes[paragraph].content);
        let mut rest = content.as_str();
        while !self.nodes[paragraph].task_text && rest.trim_start_matches(' ').starts_with('[') {
            let Some((definition, consumed)) =
                parse_link_reference_definition(rest, self.ext.attributes)
            else {
                break;
            };
            self.references
                .entry(normalize_label(&definition.label))
                .or_insert(definition);
            rest = &rest[consumed..];
        }
        let remaining = rest.to_owned();
        let has_text = !remaining.trim_matches(BLANK).is_empty();
        if let Some(source) = &mut self.nodes[paragraph].source {
            source.removed += content.len() - remaining.len();
        }
        self.nodes[paragraph].content = remaining;
        has_text
    }

    fn finalize(&mut self, node: usize) -> usize {
        let parent = self.nodes[node].parent.unwrap_or(BlockTree::ROOT);
        if !self.nodes[node].open {
            return parent;
        }
        self.nodes[node].open = false;
        match &self.nodes[node].kind {
            Kind::Paragraph => {
                if !self.resolve_reference_definitions(node) {
                    self.nodes[node].kind = Kind::ReferenceDefinitions;
                }
            }
            Kind::CodeBlock(CodeFence { fence: None, .. }) => {
                let Node {
                    content, source, ..
                } = &mut self.nodes[node];
                let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
                while lines
                    .last()
                    .is_some_and(|line| line.trim_matches(BLANK).is_empty())
                {
                    lines.pop();
                }
                if let Some(source) = source {
                    source.starts.truncate(lines.len());
                }
                *content = lines.concat();
            }
            Kind::Item(..) => self.count_blanks_across_inputs(node),
            Kind::List(_) => {
                if let Some(last) = self.nodes[node].children.last().copied() {
                    self.count_blanks_across_inputs(last);
                }
                let tight = self.list_is_tight(node);
                let items = self.nodes[node].children.clone();
                for index in std::iter::once(node).chain(items) {
                    match &mut self.nodes[index].kind {
                        Kind::List(data) | Kind::Item(data, _) => data.tight = tight,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        parent
    }

    /// Start a definition after a term paragraph: the open paragraph `container`
    /// (tight) or the closed paragraph just before it (loose). Consecutive items
    /// join the preceding definition list. Returns the new definition node.
    fn start_definition(&mut self, container: usize, all_matched: bool) -> Option<usize> {
        let (parent, term, tight) = match self.nodes[container].kind {
            Kind::Paragraph if all_matched => {
                (self.nodes[container].parent?, Some(container), true)
            }
            Kind::Paragraph => return None,
            Kind::DefinitionList => (container, None, true),
            _ => {
                let last = *self.nodes[container].children.last()?;
                if !matches!(self.nodes[last].kind, Kind::Paragraph) {
                    return None;
                }
                if matches!(self.nodes[container].kind, Kind::Item(..)) {
                    self.nodes[container].loose_content = true;
                }
                (container, Some(last), false)
            }
        };
        let list = match term {
            None => container,
            Some(term) => {
                // Pandoc takes the term text as written, without link reference definitions.
                if self.nodes[term].content.trim().is_empty() {
                    return None;
                }
                self.nodes[term].open = false;
                self.nodes[term].kind = Kind::DefinitionTerm;
                self.nodes[parent].children.pop();
                // Footnote definitions are not part of the block flow, so a list
                // continues across them.
                let previous = self.nodes[parent]
                    .children
                    .iter()
                    .rev()
                    .find(|sibling| {
                        !matches!(self.nodes[**sibling].kind, Kind::FootnoteDefinition(_))
                    })
                    .copied();
                let list = match previous {
                    Some(previous) if matches!(self.nodes[previous].kind, Kind::DefinitionList) => {
                        // Reopen it as the last child so following lines reach it.
                        self.nodes[previous].open = true;
                        let siblings = &mut self.nodes[parent].children;
                        siblings.retain(|sibling| *sibling != previous);
                        siblings.push(previous);
                        previous
                    }
                    _ => {
                        let list = self.nodes.len();
                        let depth = self.nodes[parent].depth + 1;
                        self.nodes.push(Node::new(
                            Kind::DefinitionList,
                            Some(parent),
                            self.nodes[term].start_line,
                            depth,
                        ));
                        if let Some(term) = &self.nodes[term].source {
                            self.nodes[list].source = Some(Box::new(BlockSource {
                                starts: term.starts.clone(),
                                ..BlockSource::default()
                            }));
                        }
                        self.nodes[parent].children.push(list);
                        list
                    }
                };
                self.nodes[term].parent = Some(list);
                self.nodes[term].depth = self.nodes[list].depth + 1;
                self.nodes[list].children.push(term);
                list
            }
        };
        let definition = self.nodes.len();
        let depth = self.nodes[list].depth + 1;
        self.depth_exceeded |= depth > MAX_BLOCK_DEPTH;
        self.nodes.push(Node::new(
            Kind::Definition(0, tight),
            Some(list),
            self.line_number,
            depth,
        ));
        self.nodes[list].children.push(definition);
        Some(definition)
    }

    /// Whether an open fenced div below `node` would claim a closing fence of `length`.
    fn has_open_div_at_most(&self, node: usize, length: usize) -> bool {
        let mut current = node;
        while let Some(child) = self.last_open_child(current) {
            if matches!(self.nodes[child].kind, Kind::FencedDiv(fence, ..) if fence <= length) {
                return true;
            }
            current = child;
        }
        false
    }

    /// Pandoc counts lines anew in each input. In an item that goes on into
    /// another one it finds the blank lines by numbers that can coincide: they
    /// are at the end of the item only if they form one run of numbers that
    /// reaches the current line. Of a list in the item the one that ends it counts.
    fn count_blanks_across_inputs(&mut self, item: usize) {
        if self.names.inputs.len() < 2 {
            return;
        }
        // A list can close before the blocks in it.
        let last_child = self.nodes[item].children.last().copied();
        if let Some(inner) = last_child
            && self.nodes[inner].open
            && matches!(self.nodes[inner].kind, Kind::List(_))
            && let Some(last) = self.nodes[inner].children.last().copied()
        {
            self.count_blanks_across_inputs(last);
        }
        let node = &self.nodes[item];
        let mut blanks = node.blank_lines.clone();
        for child in &node.children {
            if matches!(self.nodes[*child].kind, Kind::List(_)) {
                blanks.extend(&self.nodes[*child].blank_lines);
            }
        }
        let start_input = self.names.line(node.start_line).0;
        let line = self.line_number + usize::from(self.is_at_end);
        let (current_input, current) = self.names.line(line);
        blanks.sort_unstable();
        let is_one_run = blanks.windows(2).all(|pair| pair[1] == pair[0] + 1);
        let at_end = blanks.last().is_some_and(|last| last + 1 >= current);
        if let Some(list) = node.parent {
            self.nodes[list].blank_lines = if at_end {
                vec![current.saturating_sub(1)]
            } else {
                Vec::new()
            };
        }
        if blanks.is_empty() || start_input == current_input {
            return;
        }
        self.nodes[item].blanks_across_inputs = Some(ItemBlanks {
            inside: !is_one_run || !at_end,
            at_end,
        });
    }

    fn list_is_tight(&self, list: usize) -> bool {
        let items = &self.nodes[list].children;
        for (position, item) in items.iter().enumerate() {
            if self.nodes[*item].loose_content {
                return false;
            }
            let has_next_item = position + 1 < items.len();
            if let Some(blanks) = self.nodes[*item].blanks_across_inputs {
                if blanks.inside || blanks.at_end && has_next_item {
                    return false;
                }
                continue;
            }
            if self.nodes[*item].last_line_blank && has_next_item {
                return false;
            }
            let children = &self.nodes[*item].children;
            for (child_position, child) in children.iter().enumerate() {
                let has_next_child = child_position + 1 < children.len();
                if (has_next_item || has_next_child) && self.ends_with_blank_line(*child) {
                    return false;
                }
            }
        }
        true
    }

    fn ends_with_blank_line(&self, mut node: usize) -> bool {
        loop {
            if self.nodes[node].last_line_blank {
                return true;
            }
            match self.nodes[node].kind {
                Kind::List(_) | Kind::Item(..) => match self.nodes[node].children.last() {
                    Some(last) => node = *last,
                    None => return false,
                },
                _ => return false,
            }
        }
    }
}

fn alert_marker(rest: &[u8]) -> Option<AlertKind> {
    let text = std::str::from_utf8(rest).ok()?.trim_end();
    let name = text.strip_prefix("[!")?.strip_suffix(']')?;
    match name.to_ascii_lowercase().as_str() {
        "note" => Some(AlertKind::Note),
        "tip" => Some(AlertKind::Tip),
        "important" => Some(AlertKind::Important),
        "warning" => Some(AlertKind::Warning),
        "caution" => Some(AlertKind::Caution),
        _ => None,
    }
}

/// The level, the text and the offset of the text in `rest`.
fn atx_heading(rest: &[u8]) -> Option<(u8, String, usize)> {
    let level = rest.iter().take_while(|byte| **byte == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    if !matches!(rest.get(level), None | Some(b' ' | b'\t')) {
        return None;
    }
    let text = String::from_utf8_lossy(&rest[level..]);
    let start = level + text.len() - text.trim_start_matches([' ', '\t']).len();
    let mut text = text.trim_matches([' ', '\t']).to_owned();
    // A closing sequence of `#`s must be preceded by a space or be the whole content.
    let without_hashes = text.trim_end_matches('#');
    if without_hashes.is_empty() {
        text.clear();
    } else if without_hashes.ends_with([' ', '\t']) {
        text = without_hashes.trim_end_matches([' ', '\t']).to_owned();
    }
    Some((level as u8, text, start))
}

fn opening_fence(rest: &[u8]) -> Option<(u8, usize, String)> {
    let fence_char = *rest.first()?;
    if !matches!(fence_char, b'`' | b'~') {
        return None;
    }
    let fence_len = rest.iter().take_while(|byte| **byte == fence_char).count();
    if fence_len < 3 {
        return None;
    }
    let info = &rest[fence_len..];
    if fence_char == b'`' && info.contains(&b'`') {
        return None;
    }
    let info = String::from_utf8_lossy(info).trim().to_owned();
    Some((fence_char, fence_len, info))
}

/// `:` or `~` followed by whitespace or the end of the line.
fn definition_marker(rest: &[u8]) -> bool {
    matches!(rest.first(), Some(b':' | b'~')) && matches!(rest.get(1), None | Some(b' ' | b'\t'))
}

/// Whether only spaces are left of the line that `text` starts in.
fn ends_line(text: &str) -> bool {
    let text = text.trim_start_matches([' ', '\t']);
    text.is_empty() || text.starts_with(['\n', '\r'])
}

/// `{=format}` with nothing after it in the line, and its length.
fn raw_attribute_line(text: &str) -> Option<(String, usize)> {
    parse_raw_attribute(text).filter(|(_, consumed)| ends_line(&text[*consumed..]))
}

/// `{attributes}` with nothing after them in the line, and their length.
fn attribute_line(text: &str) -> Option<(Attr, usize)> {
    parse_attributes(text).filter(|(_, consumed)| ends_line(&text[*consumed..]))
}

/// `:::` (three or more colons) followed by attributes or one bare class word,
/// and the length of all that.
fn div_opener(source: &str) -> Option<((usize, Attr), usize)> {
    let text = source.trim_start_matches(':');
    let colons = source.len() - text.len();
    if colons < 3 {
        return None;
    }
    let text = text.trim_start_matches([' ', '\t']);
    let start = source.len() - text.len();
    let (attr, consumed) = parse_attributes(text).or_else(|| {
        let word = text.find(char::is_whitespace).unwrap_or(text.len());
        (word > 0).then(|| {
            let mut attr = Attr::empty();
            attr.classes.push(text[..word].to_owned());
            (attr, word)
        })
    })?;
    ends_line(&text[consumed..]).then_some(((colons, attr), start + consumed))
}

fn closing_div_fence(rest: &[u8]) -> Option<usize> {
    let colons = rest.iter().take_while(|byte| **byte == b':').count();
    (colons >= 3
        && rest[colons..]
            .iter()
            .all(|byte| matches!(byte, b' ' | b'\t')))
    .then_some(colons)
}

fn closing_fence(rest: &[u8], fence_char: u8, fence_len: usize) -> bool {
    let run = rest.iter().take_while(|byte| **byte == fence_char).count();
    run >= fence_len && rest[run..].iter().all(|byte| matches!(byte, b' ' | b'\t'))
}

fn setext_underline(rest: &[u8]) -> Option<u8> {
    let marker = *rest.first()?;
    let level = match marker {
        b'=' => 1,
        b'-' => 2,
        _ => return None,
    };
    let run = rest.iter().take_while(|byte| **byte == marker).count();
    rest[run..]
        .iter()
        .all(|byte| matches!(byte, b' ' | b'\t'))
        .then_some(level)
}

fn thematic_break(rest: &[u8]) -> bool {
    let Some(&marker) = rest.first() else {
        return false;
    };
    if !matches!(marker, b'*' | b'-' | b'_') {
        return false;
    }
    let mut count = 0;
    for byte in rest {
        match *byte {
            byte if byte == marker => count += 1,
            b' ' | b'\t' => {}
            _ => return false,
        }
    }
    count >= 3
}

/// Returns the list data and the marker width in bytes. `current` is the list being
/// continued, which decides whether an ambiguous letter such as `i` is roman.
fn list_marker(
    rest: &[u8],
    interrupts_paragraph: bool,
    fancy: bool,
    current: Option<ListKind>,
) -> Option<(ListData, usize)> {
    let first = *rest.first()?;
    let (kind, start, width) = if matches!(first, b'*' | b'+' | b'-') {
        (ListKind::Bullet(first), 1, 1)
    } else {
        let (style, delimiter, start, width) = ordered_marker(rest, fancy, current)?;
        (ListKind::Ordered(style, delimiter), start, width)
    };
    let after = rest.get(width).copied();
    if !matches!(after, None | Some(b' ' | b'\t')) {
        return None;
    }
    // An uppercase letter or numeral with a period needs two spaces, a tab or the end
    // of the line, so initials such as `B. Smith` stay text.
    if let ListKind::Ordered(
        ListNumberStyle::UpperAlpha | ListNumberStyle::UpperRoman,
        ListNumberDelimiter::Period,
    ) = kind
        && !(matches!(after, None | Some(b'\t')) || rest.get(width..width + 2) == Some(b"  "))
    {
        return None;
    }
    if interrupts_paragraph {
        let blank_item = rest[width..]
            .iter()
            .all(|byte| matches!(byte, b' ' | b'\t'));
        let ordered_interrupts =
            matches!(kind, ListKind::Ordered(ListNumberStyle::Decimal, _)) && start == 1;
        if blank_item || (matches!(kind, ListKind::Ordered(..)) && !ordered_interrupts) {
            return None;
        }
    }
    Some((
        ListData {
            kind,
            start,
            task: false,
            tight: true,
            marker_offset: 0,
            padding: 0,
        },
        width,
    ))
}

/// Decimal markers, plus letters and roman numerals with `.`, `)` or `(…)` when
/// `fancy_lists` is on. Returns style, delimiter, start number and width.
fn ordered_marker(
    rest: &[u8],
    fancy: bool,
    current: Option<ListKind>,
) -> Option<(ListNumberStyle, ListNumberDelimiter, u64, usize)> {
    let open_paren = fancy && rest.first() == Some(&b'(');
    let body = &rest[usize::from(open_paren)..];
    let digits = body.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let letters = body
        .iter()
        .take_while(|byte| byte.is_ascii_alphabetic())
        .count();
    let length = digits.max(letters);
    let delimiter = match (open_paren, body.get(length)?) {
        (true, b')') => ListNumberDelimiter::TwoParens,
        (false, b'.') => ListNumberDelimiter::Period,
        (false, b')') => ListNumberDelimiter::OneParen,
        _ => return None,
    };
    let width = usize::from(open_paren) + length + 1;
    if digits > 0 {
        if digits > 9 {
            return None;
        }
        let start = std::str::from_utf8(&body[..digits]).ok()?.parse().ok()?;
        return Some((ListNumberStyle::Decimal, delimiter, start, width));
    }
    if !fancy || letters == 0 {
        return None;
    }
    let marker = std::str::from_utf8(&body[..letters]).ok()?;
    let upper = marker.bytes().all(|byte| byte.is_ascii_uppercase());
    if !upper && !marker.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return None;
    }
    let (alpha_style, roman_style) = if upper {
        (ListNumberStyle::UpperAlpha, ListNumberStyle::UpperRoman)
    } else {
        (ListNumberStyle::LowerAlpha, ListNumberStyle::LowerRoman)
    };
    let alpha =
        (letters == 1).then(|| u64::from(marker.to_ascii_lowercase().as_bytes()[0] - b'a' + 1));
    let roman = roman_value(&marker.to_ascii_lowercase());
    let continuing =
        |style| matches!(current, Some(ListKind::Ordered(existing, _)) if existing == style);
    let (style, start) = match (alpha, roman) {
        (Some(alpha), _) if continuing(alpha_style) => (alpha_style, alpha),
        (_, Some(roman)) if continuing(roman_style) => (roman_style, roman),
        (Some(_), Some(roman)) if current.is_none() && marker.eq_ignore_ascii_case("i") => {
            (roman_style, roman)
        }
        (Some(alpha), _) => (alpha_style, alpha),
        (None, Some(roman)) => (roman_style, roman),
        (None, None) => return None,
    };
    Some((style, delimiter, start, width))
}

/// Lenient roman numerals as Pandoc reads them (`iiii` is 4, `mmmm` is 4000).
fn roman_value(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut total = 0;
    let thousands = rest.bytes().take_while(|byte| *byte == b'm').count();
    total += 1000 * thousands as u64;
    rest = &rest[thousands..];
    for (one, five, ten, unit) in [
        ("c", "d", "m", 100),
        ("x", "l", "c", 10),
        ("i", "v", "x", 1),
    ] {
        let nine = format!("{one}{ten}");
        let four = format!("{one}{five}");
        if let Some(after) = rest.strip_prefix(nine.as_str()) {
            total += 9 * unit;
            rest = after;
        } else if let Some(after) = rest.strip_prefix(four.as_str()) {
            total += 4 * unit;
            rest = after;
        } else {
            if let Some(after) = rest.strip_prefix(five) {
                total += 5 * unit;
                rest = after;
            }
            let ones = rest
                .bytes()
                .take_while(|byte| byte == &one.as_bytes()[0])
                .count()
                .min(4);
            total += ones as u64 * unit;
            rest = &rest[ones..];
        }
    }
    (rest.is_empty() && total > 0).then_some(total)
}

fn is_blank(rest: &[u8]) -> bool {
    rest.iter().all(|byte| matches!(byte, b' ' | b'\t'))
}

fn task_marker(rest: &[u8]) -> Option<bool> {
    let checked = match rest.get(..3)? {
        b"[ ]" => false,
        b"[x]" | b"[X]" => true,
        _ => return None,
    };
    matches!(rest.get(3), None | Some(b' ' | b'\t')).then_some(checked)
}

fn footnote_definition_start(rest: &[u8]) -> Option<(String, usize)> {
    let text = std::str::from_utf8(rest).ok()?;
    let (label, length) = footnote_label(text)?;
    text[length..].strip_prefix(':')?;
    Some((normalize_label(label), length + 1))
}

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

fn html_block_start(rest: &[u8], allow_kind_seven: bool) -> Option<u8> {
    if rest.first() != Some(&b'<') {
        return None;
    }
    let lower = rest.to_ascii_lowercase();
    for tag in ["script", "pre", "style", "textarea"] {
        if let Some(after) = lower[1..].strip_prefix(tag.as_bytes())
            && matches!(after.first(), None | Some(b' ' | b'\t' | b'>'))
        {
            return Some(1);
        }
    }
    if rest.starts_with(b"<!--") {
        return Some(2);
    }
    if rest.starts_with(b"<?") {
        return Some(3);
    }
    if rest.len() > 2 && rest.starts_with(b"<!") && rest[2].is_ascii_alphabetic() {
        return Some(4);
    }
    if rest.starts_with(b"<![CDATA[") {
        return Some(5);
    }
    let name_start = if lower.get(1) == Some(&b'/') { 2 } else { 1 };
    let name_len = lower[name_start..]
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric())
        .count();
    let name = &lower[name_start..name_start + name_len];
    if BLOCK_TAGS.iter().any(|tag| tag.as_bytes() == name) {
        let after = &lower[name_start + name_len..];
        if matches!(after.first(), None | Some(b' ' | b'\t' | b'>')) || after.starts_with(b"/>") {
            return Some(6);
        }
    }
    if allow_kind_seven {
        let text = String::from_utf8_lossy(rest);
        let length =
            super::scan::html_open_tag(&text).or_else(|| super::scan::html_closing_tag(&text))?;
        if text[length..].trim_matches([' ', '\t']).is_empty() {
            return Some(7);
        }
    }
    None
}

fn html_block_ends(kind: u8, line: &[u8]) -> bool {
    let lower = line.to_ascii_lowercase();
    let contains = |needle: &[u8]| lower.windows(needle.len()).any(|window| window == needle);
    match kind {
        1 => {
            contains(b"</script>")
                || contains(b"</pre>")
                || contains(b"</style>")
                || contains(b"</textarea>")
        }
        2 => contains(b"-->"),
        3 => contains(b"?>"),
        4 => contains(b">"),
        5 => contains(b"]]>"),
        _ => false,
    }
}

fn contains_unescaped_pipe(text: &[u8]) -> bool {
    let mut escaped = false;
    for byte in text {
        match *byte {
            b'\\' if !escaped => escaped = true,
            b'|' if !escaped => return true,
            _ => escaped = false,
        }
    }
    false
}

/// Blanks around a cell; other Unicode spaces are content.
const CELL_BLANK: [char; 2] = [' ', '\t'];

/// The place in a GFM table row of each trimmed cell. A bar right after any
/// backslash is text.
pub(super) fn table_row_cells(line: &str) -> Vec<Range<usize>> {
    let blanks_before = |text: &str| text.len() - text.trim_start_matches(CELL_BLANK).len();
    let mut start = blanks_before(line);
    let end = line.trim_end_matches(CELL_BLANK).len().max(start);
    if line[start..end].starts_with('|') {
        start += 1;
    }
    let mut cells = Vec::new();
    let mut add = |start: usize, end: usize| {
        let cell = &line[start..end];
        let start = start + blanks_before(cell);
        cells.push(start..line[start..end].trim_end_matches(CELL_BLANK).len() + start);
    };
    let first = start;
    for (offset, _) in line[first..end].match_indices('|') {
        let bar = first + offset;
        if !line[start..bar].ends_with('\\') {
            add(start, bar);
            start = bar + 1;
        }
    }
    // Blanks after the last bar are no cell.
    if start == first || start < end {
        add(start, end);
    }
    cells
}

/// Split a GFM table row into trimmed cells. `\|` becomes a literal pipe (even in code
/// spans); other escapes stay for the inline parser.
pub(super) fn split_table_row(line: &str) -> Vec<String> {
    table_row_cells(line)
        .into_iter()
        .map(|cell| line[cell].replace("\\|", "|"))
        .collect()
}

fn delimiter_row(line: &str) -> Option<Vec<Alignment>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') {
        return None;
    }
    let cells = split_table_row(trimmed);
    if cells.is_empty() {
        return None;
    }
    cells
        .iter()
        .map(|cell| {
            let left = cell.starts_with(':');
            let right = cell.ends_with(':') && cell.len() > 1;
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.bytes().all(|byte| byte == b'-') {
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
