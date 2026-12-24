//! Jira wiki markup syntax tree and block rules.
//!
//! The rules reproduce the observable behavior of the Jira parser used by
//! Pandoc 3.14 (`jira-wiki-markup`), as pinned by the differential probes in
//! `tests/compat/jira/reader/`. Like the reference, parsing never fails: the
//! document ends at the first block that cannot be parsed and the unparsable
//! remainder is dropped.

/// Nesting limit for recursive constructs; deeper input is read as literal text
/// so hostile documents cannot exhaust the stack.
pub(super) const MAX_NESTING: usize = 256;

/// Rule attempts allowed before reading stops with an error. Unclosed blocks
/// make the reference grammar exponential; it does not finish on such input.
fn step_budget(length: usize) -> u64 {
    2_000_000 + 1_000 * length as u64
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum JiraBlock {
    Para(Vec<JiraInline>),
    Header(i64, Vec<JiraInline>),
    HorizontalRule,
    List(ListStyle, Vec<Vec<JiraBlock>>),
    Table(Vec<Vec<JiraCell>>),
    BlockQuote(Vec<JiraBlock>),
    Code {
        language: String,
        parameters: Vec<Parameter>,
        text: String,
    },
    NoFormat {
        parameters: Vec<Parameter>,
        text: String,
    },
    Panel {
        parameters: Vec<Parameter>,
        blocks: Vec<JiraBlock>,
    },
    Color {
        name: String,
        blocks: Vec<JiraBlock>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ListStyle {
    CircleBullets,
    SquareBullets,
    Enumeration,
}

impl ListStyle {
    fn from_marker(marker: char) -> Option<Self> {
        match marker {
            '*' => Some(Self::CircleBullets),
            '-' => Some(Self::SquareBullets),
            '#' => Some(Self::Enumeration),
            _ => None,
        }
    }

    fn marker(self) -> char {
        match self {
            Self::CircleBullets => '*',
            Self::SquareBullets => '-',
            Self::Enumeration => '#',
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum JiraCell {
    Header(Vec<JiraBlock>),
    Body(Vec<JiraBlock>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Parameter {
    pub(super) key: String,
    pub(super) value: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Style {
    Emphasis,
    Insert,
    Strikeout,
    Strong,
    Subscript,
    Superscript,
}

impl Style {
    pub(super) fn from_delimiter(delimiter: char) -> Option<Self> {
        match delimiter {
            '_' => Some(Self::Emphasis),
            '+' => Some(Self::Insert),
            '-' => Some(Self::Strikeout),
            '*' => Some(Self::Strong),
            '~' => Some(Self::Subscript),
            '^' => Some(Self::Superscript),
            _ => None,
        }
    }
}

/// How a bracketed link target was written; the target text never includes
/// the visible label.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LinkKind {
    External,
    Email,
    Attachment,
    User,
    SmartCard,
    SmartLink,
}

/// Content that the parser remembers in case it reads the markup again. A copy
/// for each level of nested markup would take quadratic memory.
type SharedInlines = std::rc::Rc<Vec<JiraInline>>;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum JiraInline {
    Str(String),
    Space,
    Linebreak,
    SpecialChar(char),
    Styled(Style, SharedInlines),
    Monospaced(SharedInlines),
    Citation(SharedInlines),
    Link {
        kind: LinkKind,
        label: SharedInlines,
        target: String,
    },
    AutoLink(String),
    Image {
        parameters: Vec<Parameter>,
        source: String,
    },
    Anchor(String),
    Entity(String),
    Emoji(&'static str),
    ColorInline(String, SharedInlines),
}

/// Parser flags that change which characters end an inline run.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(super) struct Flags {
    pub(super) in_link: bool,
    pub(super) in_list: bool,
    pub(super) in_table: bool,
    pub(super) no_newlines: bool,
}

pub(super) type MemoKey = (usize, u8, Flags, bool);

pub(super) struct Parser {
    pub(super) chars: Vec<char>,
    pub(super) pos: usize,
    pub(super) flags: Flags,
    pub(super) preserve_tabs: bool,
    pub(super) depth: usize,
    steps_left: u64,
    /// Memoized inline construct attempts keyed by position, construct and flags.
    pub(super) memo: std::collections::HashMap<MemoKey, Option<(usize, Flags, Box<JiraInline>)>>,
    /// Positions of possible closing delimiters, built on first use per
    /// delimiter, so openers without any later closer fail without scanning.
    pub(super) closers: std::collections::HashMap<(String, bool), Vec<usize>>,
    /// End position of the last icon or bare URL, after which delimited
    /// markup may open even though the previous character is alphanumeric.
    pub(super) non_str_end: Option<usize>,
}

/// Parse a Jira document. Unparsable trailing content is dropped, as in the
/// reference reader.
pub(super) fn parse_document(source: &str, preserve_tabs: bool) -> Result<Vec<JiraBlock>, String> {
    let mut parser = Parser {
        chars: source.replace("\r\n", "\n").chars().collect(),
        pos: 0,
        flags: Flags::default(),
        preserve_tabs,
        depth: 0,
        steps_left: step_budget(source.len()),
        memo: std::collections::HashMap::new(),
        non_str_end: None,
        closers: std::collections::HashMap::new(),
    };
    let mut blocks = Vec::new();
    loop {
        parser.skip_blank_lines();
        if parser.at_end() {
            break;
        }
        match parser.block() {
            Some(block) => blocks.push(block),
            None => break,
        }
    }
    if parser.steps_left == 0 {
        return Err("the source needs too much backtracking".into());
    }
    Ok(blocks)
}

const BLOCK_NAMES: [&str; 5] = ["code", "color", "noformat", "panel", "quote"];

impl Parser {
    pub(super) fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    pub(super) fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    pub(super) fn starts_with_at(&self, at: usize, text: &str) -> bool {
        for (index, expected) in (at..).zip(text.chars()) {
            if self.chars.get(index) != Some(&expected) {
                return false;
            }
        }
        true
    }

    pub(super) fn starts_with(&self, text: &str) -> bool {
        self.starts_with_at(self.pos, text)
    }

    pub(super) fn eat(&mut self, text: &str) -> bool {
        if self.starts_with(text) {
            self.pos += text.chars().count();
            true
        } else {
            false
        }
    }

    pub(super) fn eat_char(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(' ') {
            self.pos += 1;
        }
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    /// Consume optional spaces/tabs followed by a newline.
    fn blank_line(&mut self) -> bool {
        let start = self.pos;
        self.skip_whitespace();
        if self.eat_char('\n') {
            true
        } else {
            self.pos = start;
            false
        }
    }

    /// Skip blank lines, including trailing whitespace at the end of input.
    fn skip_blank_lines(&mut self) {
        while self.blank_line() {}
        if self.blank_rest_of_line_at(self.pos) {
            self.skip_whitespace();
        }
    }

    /// Spaces/tabs followed by a newline or the end of input.
    pub(super) fn blank_rest_of_line_at(&self, at: usize) -> bool {
        let mut index = at;
        while matches!(self.chars.get(index), Some(' ' | '\t')) {
            index += 1;
        }
        matches!(self.chars.get(index), None | Some('\n'))
    }

    /// Skip at most one line ending, including whitespace before it.
    fn skip_one_newline(&mut self) {
        self.blank_line();
    }

    pub(super) fn with_flags<T>(
        &mut self,
        update: impl FnOnce(&mut Flags),
        parse: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let saved = self.flags;
        update(&mut self.flags);
        let result = parse(self);
        self.flags = saved;
        result
    }

    /// Run `parse`, restoring the position when it fails.
    pub(super) fn attempt<T>(&mut self, parse: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        self.steps_left = self.steps_left.saturating_sub(1);
        if self.steps_left == 0 {
            return None;
        }
        let start = self.pos;
        let non_str_end = self.non_str_end;
        let result = parse(self);
        if result.is_none() {
            self.pos = start;
            self.non_str_end = non_str_end;
        }
        result
    }

    /// Guard recursive constructs against unbounded nesting.
    pub(super) fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= MAX_NESTING {
            return None;
        }
        self.depth += 1;
        let result = self.attempt(parse);
        self.depth -= 1;
        result
    }

    /// Whether the line starting at `at` begins a new block, ending a paragraph.
    pub(super) fn ends_paragraph_at(&self, at: usize) -> bool {
        if at >= self.chars.len() || self.blank_rest_of_line_at(at) {
            return true;
        }
        if self.chars.get(at) == Some(&'h')
            && matches!(self.chars.get(at + 1), Some('1'..='6'))
            && self.chars.get(at + 2) == Some(&'.')
        {
            return true;
        }
        // The reference's rule check consumes "----" before requiring a blank
        // rest of line; a failed check does not fall through to list starts.
        if self.starts_with_at(at, "----") {
            return self.blank_rest_of_line_at(at + 4);
        }
        if self.list_marker_at(at).is_some() {
            return true;
        }
        if self.chars.get(at) == Some(&'|') {
            return true;
        }
        if self.chars.get(at) == Some(&'{')
            && BLOCK_NAMES
                .iter()
                .any(|name| self.starts_with_at(at + 1, name))
        {
            return true;
        }
        self.starts_with_at(at, "bq.")
    }

    /// Markers of a list item line starting at `at`: optional indentation,
    /// one or more of `*-#`, then a space or tab.
    fn list_marker_at(&self, at: usize) -> Option<(usize, Vec<char>)> {
        let mut index = at;
        while matches!(self.chars.get(index), Some(' ' | '\t')) {
            index += 1;
        }
        let marker_start = index;
        while matches!(self.chars.get(index), Some('*' | '-' | '#')) {
            index += 1;
        }
        if index == marker_start || !matches!(self.chars.get(index), Some(' ' | '\t')) {
            return None;
        }
        Some((index, self.chars[marker_start..index].to_vec()))
    }

    pub(super) fn block(&mut self) -> Option<JiraBlock> {
        self.nested(|parser| {
            parser
                .attempt(Self::horizontal_rule)
                .or_else(|| parser.attempt(Self::header))
                .or_else(|| parser.attempt(|parser| parser.list(0)))
                .or_else(|| parser.attempt(Self::table))
                .or_else(|| parser.attempt(Self::block_quote))
                .or_else(|| parser.attempt(Self::code))
                .or_else(|| parser.attempt(Self::no_format))
                .or_else(|| parser.attempt(Self::panel))
                .or_else(|| parser.attempt(Self::color))
                .or_else(|| parser.attempt(Self::para))
        })
    }

    /// Blocks allowed inside a list item; nested lists are handled by the item.
    fn list_content_block(&mut self) -> Option<JiraBlock> {
        self.nested(|parser| {
            parser
                .attempt(Self::horizontal_rule)
                .or_else(|| parser.attempt(Self::header))
                .or_else(|| parser.attempt(Self::table))
                .or_else(|| parser.attempt(Self::block_quote))
                .or_else(|| parser.attempt(Self::code))
                .or_else(|| parser.attempt(Self::no_format))
                .or_else(|| parser.attempt(Self::panel))
                .or_else(|| parser.attempt(Self::color))
                .or_else(|| parser.attempt(Self::para))
        })
    }

    /// Blocks allowed inside a table cell; a table inside a list item cannot
    /// contain lists.
    fn cell_block(&mut self) -> Option<JiraBlock> {
        self.nested(|parser| {
            parser
                .attempt(Self::horizontal_rule)
                .or_else(|| parser.attempt(Self::header))
                .or_else(|| parser.attempt(|parser| parser.list(0)))
                .or_else(|| parser.attempt(Self::block_quote))
                .or_else(|| parser.attempt(Self::code))
                .or_else(|| parser.attempt(Self::no_format))
                .or_else(|| parser.attempt(Self::panel))
                .or_else(|| parser.attempt(Self::color))
                .or_else(|| parser.attempt(Self::para))
        })
    }

    fn horizontal_rule(&mut self) -> Option<JiraBlock> {
        if !self.eat("----") {
            return None;
        }
        self.skip_whitespace();
        (self.at_end() || self.eat_char('\n')).then_some(JiraBlock::HorizontalRule)
    }

    fn header(&mut self) -> Option<JiraBlock> {
        if self.peek() != Some('h') || self.peek_at(2) != Some('.') {
            return None;
        }
        let level = self
            .peek_at(1)?
            .to_digit(10)
            .filter(|n| (1..=6).contains(n))?;
        self.pos += 3;
        self.skip_spaces();
        let inlines = self.inlines_until_line_end()?;
        Some(JiraBlock::Header(i64::from(level), normalize(inlines)))
    }

    /// Inlines up to and including the next newline (or the end of input).
    fn inlines_until_line_end(&mut self) -> Option<Vec<JiraInline>> {
        let mut inlines = Vec::new();
        loop {
            if self.at_end() || self.eat_char('\n') {
                return Some(inlines);
            }
            inlines.push(self.inline()?);
        }
    }

    fn para(&mut self) -> Option<JiraBlock> {
        // Trailing whitespace at the end of input is not a paragraph.
        if self.chars[self.pos.min(self.chars.len())..]
            .iter()
            .all(|c| *c == ' ')
        {
            return None;
        }
        if self.flags.in_list {
            if self.blank_rest_of_line_at(self.pos) {
                return None;
            }
            let start = self.pos;
            let rule = self.horizontal_rule().is_some();
            self.pos = start;
            if rule {
                return None;
            }
        }
        let mut inlines = Vec::new();
        while let Some(inline) = self.inline() {
            inlines.push(inline);
        }
        if inlines.is_empty() {
            return None;
        }
        Some(JiraBlock::Para(normalize(inlines)))
    }

    /// A list whose items are at `depth` (zero-based count of leading markers).
    fn list(&mut self, depth: usize) -> Option<JiraBlock> {
        // A new list cannot start inside a list item; deeper lists are
        // handled by the item itself.
        if depth >= MAX_NESTING || (depth == 0 && self.flags.in_list) {
            return None;
        }
        let (_, markers) = self.list_marker_at(self.pos)?;
        let style = ListStyle::from_marker(*markers.get(depth)?)?;
        let mut items = Vec::new();
        if markers.len() > depth + 1 {
            // A first line marked deeper than `depth` becomes an item whose
            // content starts with the deeper list.
            let item = self.with_flags(
                |flags| flags.in_list = true,
                |parser| {
                    let nested = parser.nested(|parser| parser.list(depth + 1))?;
                    Some(parser.list_item_rest(depth, vec![nested]))
                },
            )?;
            items.push(item);
        }
        loop {
            let start = self.pos;
            if !items.is_empty() {
                self.skip_one_newline();
            }
            match self.list_item(depth, style) {
                Some(item) => items.push(item),
                None => {
                    self.pos = start;
                    break;
                }
            }
        }
        (!items.is_empty()).then_some(JiraBlock::List(style, items))
    }

    fn list_item(&mut self, depth: usize, style: ListStyle) -> Option<Vec<JiraBlock>> {
        let (after_markers, markers) = self.list_marker_at(self.pos)?;
        if markers.len() != depth + 1 || markers.last() != Some(&style.marker()) {
            return None;
        }
        self.pos = after_markers;
        self.eat_char(' ');
        self.with_flags(
            |flags| flags.in_list = true,
            |parser| {
                let first = parser.list_content_block()?;
                Some(parser.list_item_rest(depth, vec![first]))
            },
        )
    }

    /// Continue an item after its first block: further blocks, each on the
    /// next line, and deeper lists, until a blank line, rule or sibling item.
    fn list_item_rest(&mut self, depth: usize, mut blocks: Vec<JiraBlock>) -> Vec<JiraBlock> {
        loop {
            let start = self.pos;
            self.skip_one_newline();
            if let Some((_, markers)) = self.list_marker_at(self.pos) {
                if markers.len() > depth + 1
                    && let Some(nested) = self.nested(|parser| parser.list(depth + 1))
                {
                    blocks.push(nested);
                    continue;
                }
                self.pos = start;
                break;
            }
            // A rule ends the list; it can only be an item's first block. So
            // does a line starting with marker characters that do not form an
            // item marker.
            let mut first = self.pos;
            while self.chars.get(first) == Some(&' ') {
                first += 1;
            }
            if matches!(self.chars.get(first), Some('*' | '-' | '#'))
                || self.attempt(Self::horizontal_rule).is_some()
            {
                self.pos = start;
                break;
            }
            match self.list_content_block() {
                Some(block) => blocks.push(block),
                None => {
                    self.pos = start;
                    break;
                }
            }
        }
        blocks
    }

    fn table(&mut self) -> Option<JiraBlock> {
        if self.flags.in_table {
            return None;
        }
        let mut rows = Vec::new();
        while let Some(row) = self.attempt(Self::table_row) {
            rows.push(row);
        }
        (!rows.is_empty()).then_some(JiraBlock::Table(rows))
    }

    fn table_row(&mut self) -> Option<Vec<JiraCell>> {
        self.skip_whitespace();
        if self.peek() != Some('|') {
            return None;
        }
        let mut cells = Vec::new();
        loop {
            if self.row_end() {
                break;
            }
            // One pipe opens a body cell, a longer run a header cell.
            let marker_start = self.pos;
            while self.eat_char('|') {}
            let header = match self.pos - marker_start {
                // A cell interrupted mid-line (by a closing macro tag) ends the
                // row and the table; the remainder is parsed as following blocks.
                0 => break,
                1 => false,
                _ => true,
            };
            let blocks = self.with_flags(
                |flags| flags.in_table = true,
                |parser| {
                    let mut blocks = Vec::new();
                    // Each block in a cell may be indented, except that inside a
                    // list item only the first block's indentation is skipped.
                    while let Some(block) = {
                        if blocks.is_empty() || !parser.flags.in_list {
                            parser.skip_whitespace();
                        }
                        parser.cell_block()
                    } {
                        // A list in a cell keeps the newline that ended its
                        // last item, so the row continues on the next line.
                        if matches!(block, JiraBlock::List(..)) {
                            parser.eat_char('\n');
                        }
                        blocks.push(block);
                        // Inside a list item, a cell block also takes one
                        // following newline, so the row continues on the next
                        // line.
                        if parser.flags.in_list {
                            parser.eat_char('\n');
                        }
                    }
                    Some(blocks)
                },
            )?;
            cells.push(if header {
                JiraCell::Header(blocks)
            } else {
                JiraCell::Body(blocks)
            });
        }
        (!cells.is_empty()).then_some(cells)
    }

    /// Optional closing pipes, trailing whitespace, then a newline or the end.
    fn row_end(&mut self) -> bool {
        let start = self.pos;
        while self.eat_char('|') {}
        self.skip_whitespace();
        if self.at_end() || self.eat_char('\n') {
            true
        } else {
            self.pos = start;
            false
        }
    }

    fn block_quote(&mut self) -> Option<JiraBlock> {
        self.attempt(Self::bq_line)
            .or_else(|| self.attempt(Self::quote_macro))
    }

    fn bq_line(&mut self) -> Option<JiraBlock> {
        if !self.eat("bq.") {
            return None;
        }
        self.skip_spaces();
        // Unlike paragraphs, the reference keeps trailing spaces here.
        let inlines = self.inlines_until_line_end()?;
        Some(JiraBlock::BlockQuote(vec![JiraBlock::Para(inlines)]))
    }

    fn quote_macro(&mut self) -> Option<JiraBlock> {
        if !self.eat("{quote}") {
            return None;
        }
        self.blank_line();
        self.skip_spaces();
        let blocks = self.blocks_until("{quote}")?;
        Some(JiraBlock::BlockQuote(blocks))
    }

    /// Blocks up to and including `closing`; blank lines between blocks are skipped.
    /// Inside a list item, blank lines are not skipped (they end the item), so
    /// only one newline may separate blocks there.
    fn blocks_until(&mut self, closing: &str) -> Option<Vec<JiraBlock>> {
        if !self.closer_after(closing, self.pos, false) {
            return None;
        }
        let mut blocks = Vec::new();
        loop {
            if self.eat(closing) {
                return Some(blocks);
            }
            blocks.push(self.block()?);
            if self.flags.in_list {
                self.skip_one_newline();
            } else {
                self.skip_blank_lines();
            }
        }
    }

    fn code(&mut self) -> Option<JiraBlock> {
        if !self.eat("{code") {
            return None;
        }
        let (language, parameters) = self.parameters();
        if !self.eat_char('}') || !self.blank_line() {
            return None;
        }
        // Only a closing tag at the end of a line ends the block; earlier
        // `{code}` tags are content.
        let start = self.pos;
        while !(self.starts_with("{code}") && self.blank_rest_of_line_at(self.pos + 6)) {
            if self.at_end() {
                return None;
            }
            self.pos += 1;
        }
        let text = self.chars[start..self.pos].iter().collect();
        self.pos += 6;
        self.skip_whitespace();
        self.eat_char('\n');
        Some(JiraBlock::Code {
            language,
            parameters,
            text,
        })
    }

    fn no_format(&mut self) -> Option<JiraBlock> {
        if !self.eat("{noformat") {
            return None;
        }
        let (_, parameters) = self.parameters();
        if !self.eat_char('}') {
            return None;
        }
        self.blank_line();
        let text = self.raw_until("{noformat}")?;
        self.blank_line();
        Some(JiraBlock::NoFormat { parameters, text })
    }

    fn raw_until(&mut self, closing: &str) -> Option<String> {
        let start = self.pos;
        while !self.starts_with(closing) {
            if self.at_end() {
                return None;
            }
            self.pos += 1;
        }
        let text = self.chars[start..self.pos].iter().collect();
        self.eat(closing);
        Some(text)
    }

    fn panel(&mut self) -> Option<JiraBlock> {
        if !self.eat("{panel") {
            return None;
        }
        let (_, parameters) = self.parameters();
        if !self.eat("}\n") {
            return None;
        }
        let blocks = self.blocks_until("{panel}")?;
        self.skip_whitespace();
        if !self.at_end() && !self.eat_char('\n') {
            return None;
        }
        Some(JiraBlock::Panel { parameters, blocks })
    }

    fn color(&mut self) -> Option<JiraBlock> {
        if !self.eat("{color:") {
            return None;
        }
        let name = self.color_name()?;
        if !self.eat_char('}') {
            return None;
        }
        let blocks = self.blocks_until("{color}")?;
        self.skip_whitespace();
        if !self.at_end() && !self.eat_char('\n') {
            return None;
        }
        Some(JiraBlock::Color { name, blocks })
    }

    /// A `#` followed by six hex digits, or a run of letters.
    pub(super) fn color_name(&mut self) -> Option<String> {
        let start = self.pos;
        if self.eat_char('#') {
            for _ in 0..6 {
                if !self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                    self.pos = start;
                    return None;
                }
                self.pos += 1;
            }
        } else {
            while self.peek().is_some_and(char::is_alphabetic) {
                self.pos += 1;
            }
            if self.pos == start {
                return None;
            }
        }
        Some(self.chars[start..self.pos].iter().collect())
    }

    /// Macro parameters after `:`: an optional bare first word (a code
    /// language) and `key=value` pairs separated by `|`.
    fn parameters(&mut self) -> (String, Vec<Parameter>) {
        if !self.eat_char(':') {
            return (String::new(), Vec::new());
        }
        let mut language = String::new();
        let start = self.pos;
        let key = self.parameter_text(is_parameter_key_char);
        if !key.is_empty() {
            if self.eat_char('|') || self.peek() == Some('}') {
                language = key;
            } else {
                self.pos = start;
            }
        }
        let mut parameters = Vec::new();
        loop {
            let start = self.pos;
            let key = self.parameter_text(is_parameter_key_char);
            let value = if !key.is_empty() && self.eat_char('=') {
                self.parameter_text(|c| {
                    !matches!(c, '"' | '\'' | '\n' | '\r' | '|' | '{' | '}' | '=')
                })
            } else {
                String::new()
            };
            if value.is_empty() {
                self.pos = start;
                break;
            }
            parameters.push(Parameter { key, value });
            let separator = self.pos;
            if !self.eat_char('|') {
                break;
            }
            if self
                .parameter_text_at(self.pos, is_parameter_key_char)
                .is_none_or(|end| self.chars.get(end) != Some(&'='))
            {
                self.pos = separator;
                break;
            }
        }
        (language, parameters)
    }

    fn parameter_text(&mut self, accept: impl Fn(char) -> bool) -> String {
        let start = self.pos;
        while self.peek().is_some_and(&accept) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn parameter_text_at(&self, at: usize, accept: impl Fn(char) -> bool) -> Option<usize> {
        let mut index = at;
        while self.chars.get(index).copied().is_some_and(&accept) {
            index += 1;
        }
        (index > at).then_some(index)
    }
}

fn is_parameter_key_char(c: char) -> bool {
    !matches!(
        c,
        '"' | '\'' | '\t' | '\n' | '\r' | ' ' | '|' | '{' | '}' | '='
    )
}

/// Drop a lone trailing space or line break and spaces adjacent to line breaks.
pub(super) fn normalize(inlines: Vec<JiraInline>) -> Vec<JiraInline> {
    let mut out = Vec::with_capacity(inlines.len());
    let mut rest = inlines.as_slice();
    loop {
        match rest {
            [] => break,
            [JiraInline::Space] | [JiraInline::Linebreak] => break,
            [JiraInline::Space, JiraInline::Linebreak, tail @ ..]
            | [JiraInline::Linebreak, JiraInline::Space, tail @ ..] => {
                out.push(JiraInline::Linebreak);
                rest = tail;
            }
            [first, tail @ ..] => {
                out.push(first.clone());
                rest = tail;
            }
        }
    }
    out
}
