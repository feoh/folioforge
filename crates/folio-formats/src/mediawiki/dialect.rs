//! MediaWiki block and inline rules.
//!
//! The parser mirrors the backtracking structure of the Pandoc 3.14 reader:
//! every rule either succeeds or restores the position (and the shared link,
//! category and identifier state) it started from. Nested content such as list
//! items, table cells and definition terms is extracted as text and parsed by a
//! sub-parser whose first line does not start in column one, so rules that are
//! anchored to column one (headings, lists, tables) only apply on later lines.
//! A wikitable that cannot be completed after `{|` is the one hard failure.
use super::inlines::{encode, extend, push, stringify, text, trim};
use super::lexicon;
use super::table::{self, ParsedCell, ParsedTable};
use crate::common::closing::LastMarks;
use crate::creole::uri::is_registered_scheme;
use crate::dokuwiki::uri::decode_reference;
use crate::tiki::{IdentifierOptions, inline_list_to_identifier};
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    QuoteType, Target,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// Default nesting budget for emphasis and strong emphasis.
const MAX_NESTING: usize = 6;

/// Extensions that change how the source is read.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Dialect {
    pub identifiers: IdentifierOptions,
    pub smart: bool,
}

/// A source that Pandoc's reader rejects; positions are 1-based.
#[derive(Debug)]
pub(super) struct ParseFailure {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// State shared by the main parser and every sub-parser.
struct State {
    dialect: Dialect,
    /// Inside double quotes, where another quotation cannot open.
    in_quotes: bool,
    next_link_number: u32,
    categories: Vec<Inline>,
    used_identifiers: HashSet<String>,
    /// For the text of a heading, a number from which on to look for one that
    /// is free.
    next_numbers: HashMap<String, usize>,
    identifier_log: Vec<String>,
    behavior_switches: Vec<String>,
    nesting_budget: usize,
    /// Current block/inline rule recursion and its ceiling; exceeding the
    /// ceiling aborts the parse instead of exhausting the stack.
    depth: usize,
    max_depth: usize,
    /// Rule entries so far and their ceiling. Wikitables nested in cells are
    /// parsed twice per level (as Pandoc does, so state effects double), which
    /// is exponential in table depth; the budget turns that into an error.
    steps: u64,
    max_steps: u64,
    aborted: Option<Abort>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Abort {
    TooDeep,
    TooComplex,
}

/// Rule entries allowed per input character, plus a fixed allowance; ordinary
/// documents use a small fraction of this.
const STEPS_PER_CHAR: u64 = 500;
const BASE_STEPS: u64 = 2_000_000;

/// The parsed body plus the behavior switches (`__TOC__` and similar) that the
/// reference reader records as boolean metadata.
pub(super) struct ParsedSource {
    pub blocks: Vec<Block>,
    pub behavior_switches: Vec<String>,
}

/// An unrecoverable failure inside a wikitable (input already consumed).
struct TableFailure {
    at: usize,
}

#[derive(Clone, Copy)]
struct Mark {
    pos: usize,
    next_link_number: u32,
    categories: usize,
    identifiers: usize,
    behavior_switches: usize,
}

struct Tag {
    name: String,
    closing: bool,
    raw: String,
    end: usize,
    attributes: Vec<(String, String)>,
}

impl Tag {
    /// The reader treats any tag whose source contains `/` as self-closing.
    fn self_closing(&self) -> bool {
        self.raw.contains('/')
    }

    fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

/// Parse normalized MediaWiki source (no carriage returns, tabs expanded).
pub(super) fn parse(
    source: &[char],
    dialect: Dialect,
    max_depth: usize,
) -> Result<ParsedSource, ParseFailure> {
    let mut state = State {
        dialect,
        in_quotes: false,
        next_link_number: 1,
        categories: Vec::new(),
        used_identifiers: HashSet::new(),
        next_numbers: HashMap::new(),
        identifier_log: Vec::new(),
        behavior_switches: Vec::new(),
        nesting_budget: MAX_NESTING,
        depth: 0,
        max_depth,
        steps: 0,
        max_steps: BASE_STEPS + STEPS_PER_CHAR * source.len() as u64,
        aborted: None,
    };
    let mut parser = Parser {
        src: source.to_vec(),
        pos: 0,
        first_column_one: true,
        state: &mut state,
        failed: HashSet::new(),
        closings: LastMarks::default(),
        last_close_tags: RefCell::default(),
    };
    let parsed = parser.many_blocks();
    if let Some(abort) = parser.state.aborted {
        let message = match abort {
            Abort::TooDeep => format!("markup is nested more than {max_depth} levels deep"),
            Abort::TooComplex => {
                "markup is too complex to parse (deeply nested wikitables)".to_owned()
            }
        };
        return Err(ParseFailure {
            line: 1,
            column: 1,
            message,
        });
    }
    let mut blocks = match parsed {
        Ok(blocks) => blocks,
        Err(failure) => {
            let message = parser.describe_unexpected(failure.at);
            return Err(parser.failure(failure.at, message));
        }
    };
    let stop = parser.pos;
    parser.skip_whitespace();
    if parser.pos < parser.src.len() {
        // The reference consumes the stray tag before reporting it.
        let (at, message) = match parser.html_tag_at(parser.pos) {
            Some(tag) if tag.closing => (
                tag.end,
                format!("unexpected (TagClose {:?},{:?})", tag.name, tag.raw),
            ),
            _ => (stop, "unexpected end of input".to_owned()),
        };
        return Err(parser.failure(at, message));
    }
    let categories = std::mem::take(&mut parser.state.categories);
    if !categories.is_empty() {
        let mut paragraph = Vec::new();
        for (index, link) in categories.into_iter().enumerate() {
            if index > 0 {
                push(&mut paragraph, Inline::Space);
            }
            push(&mut paragraph, link);
        }
        blocks.push(Block::Para(paragraph));
    }
    let behavior_switches = std::mem::take(&mut parser.state.behavior_switches);
    Ok(ParsedSource {
        blocks,
        behavior_switches,
    })
}

/// Memo key for failed `{{...}}` attempts (inline rule keys use `char << 3`).
const TEMPLATE_RULE: u32 = u32::MAX;

/// An alternative tried by `inline` for a given leading character.
type InlineRule<'s> = fn(&mut Parser<'s>) -> Option<Vec<Inline>>;

struct Parser<'s> {
    src: Vec<char>,
    pos: usize,
    /// Whether index 0 counts as column one (false for nested content).
    first_column_one: bool,
    state: &'s mut State,
    /// Rule attempts known to fail: (rule, position, nesting budget).
    failed: HashSet<(u32, usize, usize)>,
    closings: LastMarks,
    /// Where each element is closed last.
    last_close_tags: RefCell<HashMap<String, Option<usize>>>,
}

fn is_list_start_char(ch: char) -> bool {
    matches!(ch, '*' | '#' | ':' | ';')
}

fn is_space_char(ch: char) -> bool {
    matches!(ch, ' ' | '\t')
}

fn is_uri_word_char(ch: char) -> bool {
    ch.is_alphanumeric()
        || matches!(
            ch,
            '#' | '$' | '%' | '+' | '/' | '@' | '\\' | '_' | '-' | '&' | '='
        )
}

fn is_cjk(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x1100..=0x11FF
            | 0x2E80..=0x2FDF
            | 0x2FF0..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFFEF
            | 0x1F200..=0x1F2FF
            | 0x20000..=0x3FFFF
    )
}

/// An opening tag with any other attribute name is read as text.
fn is_attribute_name(name: &str) -> bool {
    name.starts_with(char::is_alphabetic)
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || matches!(character, '-' | ':' | '_'))
}

fn default_list_attributes() -> ListAttributes {
    ListAttributes {
        start: 1,
        style: ListNumberStyle::DefaultStyle,
        delimiter: ListNumberDelimiter::DefaultDelim,
    }
}

fn first_para_to_plain(mut blocks: Vec<Block>) -> Vec<Block> {
    if let Some(Block::Para(inlines)) = blocks.first_mut() {
        let inlines = std::mem::take(inlines);
        blocks[0] = Block::Plain(inlines);
    }
    blocks
}

fn single_para_to_plain(blocks: Vec<Block>) -> Vec<Block> {
    match <[Block; 1]>::try_from(blocks) {
        Ok([Block::Para(inlines)]) => vec![Block::Plain(inlines)],
        Ok([block]) => vec![block],
        Err(blocks) => blocks,
    }
}

/// `addUnderscores`: words joined by `_`, runs of `_` collapsed and trailing
/// underscores dropped.
fn add_underscores(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("_");
    let mut output = String::with_capacity(joined.len());
    for ch in joined.chars() {
        if ch == '_' && output.ends_with('_') {
            continue;
        }
        output.push(ch);
    }
    while output.ends_with('_') {
        output.pop();
    }
    output
}

fn trim_code(value: &str) -> String {
    let value = value.strip_prefix('\n').unwrap_or(value);
    value.trim_end_matches('\n').to_owned()
}

fn escape_uri(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_whitespace()
            || matches!(
                ch,
                '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`'
            )
        {
            let mut buffer = [0; 4];
            for byte in ch.encode_utf8(&mut buffer).bytes() {
                output.push_str(&format!("%{byte:02X}"));
            }
        } else {
            output.push(ch);
        }
    }
    output
}

/// Decode a character reference at the start of `chars`, returning the text
/// and the number of characters consumed.
fn character_reference(chars: &[char]) -> Option<(String, usize)> {
    if chars.first() != Some(&'&') {
        return None;
    }
    let end = chars.iter().take(40).position(|ch| *ch == ';')?;
    let body: String = chars[1..end].iter().collect();
    Some((decode_reference(&body)?, end + 1))
}

/// Pandoc's `fromEntities`, applied to bare and bracketed URIs: a reference
/// runs from `&` to the next whitespace or `;`, and the `;` is optional.
fn from_entities(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        output.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let name_end = after
            .find(|ch: char| ch.is_whitespace() || ch == ';')
            .unwrap_or(after.len());
        match decode_reference(&after[..name_end]) {
            Some(decoded) => {
                output.push_str(&decoded);
                let skip = if after[name_end..].starts_with(';') {
                    name_end + 1
                } else {
                    name_end
                };
                rest = &after[skip..];
            }
            None => {
                output.push('&');
                rest = after;
            }
        }
    }
    output.push_str(rest);
    output
}

/// Replace every valid character reference in `value`.
fn decode_entities(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut output = String::with_capacity(value.len());
    let mut index = 0;
    while index < chars.len() {
        if let Some((decoded, length)) = character_reference(&chars[index..]) {
            output.push_str(&decoded);
            index += length;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

/// Text content of a fragment: tags removed and references decoded.
fn inner_text(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut stripped = String::with_capacity(value.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '<'
            && chars
                .get(index + 1)
                .is_some_and(|ch| ch.is_ascii_alphabetic() || matches!(ch, '/' | '!'))
        {
            if let Some(close) = chars[index..].iter().position(|ch| *ch == '>') {
                index += close + 1;
                continue;
            }
        }
        stripped.push(chars[index]);
        index += 1;
    }
    decode_entities(&stripped)
}

impl<'s> Parser<'s> {
    // ----- primitives -------------------------------------------------------

    fn peek(&self) -> Option<char> {
        self.src.get(self.pos).copied()
    }

    fn char_at(&self, index: usize) -> Option<char> {
        self.src.get(index).copied()
    }

    fn looking_at_from(&self, index: usize, literal: &str) -> bool {
        for (at, expected) in (index..).zip(literal.chars()) {
            if self.char_at(at) != Some(expected) {
                return false;
            }
        }
        true
    }

    fn looking_at(&self, literal: &str) -> bool {
        self.looking_at_from(self.pos, literal)
    }

    fn eat(&mut self, literal: &str) -> bool {
        if self.looking_at(literal) {
            self.pos += literal.chars().count();
            true
        } else {
            false
        }
    }

    fn eat_ignoring_case(&mut self, literal: &str) -> bool {
        let end = self.pos + literal.chars().count();
        let found = self.src.get(self.pos..end).is_some_and(|found| {
            found
                .iter()
                .collect::<String>()
                .eq_ignore_ascii_case(literal)
        });
        if found {
            self.pos = end;
        }
        found
    }

    fn slice(&self, start: usize, end: usize) -> String {
        self.src[start..end].iter().collect()
    }

    fn is_column_one(&self, index: usize) -> bool {
        if index == 0 {
            self.first_column_one
        } else {
            self.char_at(index - 1) == Some('\n')
        }
    }

    fn skip_spaces_from(&self, index: usize) -> usize {
        let mut at = index;
        while self.char_at(at).is_some_and(is_space_char) {
            at += 1;
        }
        at
    }

    fn skip_spaces(&mut self) {
        self.pos = self.skip_spaces_from(self.pos);
    }

    /// Parsec `spaces`: any whitespace, including newlines.
    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            pos: self.pos,
            next_link_number: self.state.next_link_number,
            categories: self.state.categories.len(),
            identifiers: self.state.identifier_log.len(),
            behavior_switches: self.state.behavior_switches.len(),
        }
    }

    fn reset(&mut self, mark: Mark) {
        self.pos = mark.pos;
        self.state.next_link_number = mark.next_link_number;
        self.state.categories.truncate(mark.categories);
        self.state
            .behavior_switches
            .truncate(mark.behavior_switches);
        while self.state.identifier_log.len() > mark.identifiers {
            if let Some(identifier) = self.state.identifier_log.pop() {
                self.state.used_identifiers.remove(&identifier);
                self.state.next_numbers.clear();
            }
        }
    }

    /// Run `rule` over extracted text whose first line is not in column one.
    fn sub_parse<T>(&mut self, text: &str, rule: impl FnOnce(&mut Parser<'_>) -> T) -> T {
        let mut parser = Parser {
            src: text.chars().collect(),
            pos: 0,
            first_column_one: false,
            state: &mut *self.state,
            failed: HashSet::new(),
            closings: LastMarks::default(),
            last_close_tags: RefCell::default(),
        };
        rule(&mut parser)
    }

    fn failure(&self, at: usize, message: String) -> ParseFailure {
        let at = at.min(self.src.len());
        let line = self.src[..at].iter().filter(|ch| **ch == '\n').count() + 1;
        let line_start = self.src[..at]
            .iter()
            .rposition(|ch| *ch == '\n')
            .map_or(0, |index| index + 1);
        ParseFailure {
            line,
            column: at - line_start + 1,
            message,
        }
    }

    fn describe_unexpected(&self, at: usize) -> String {
        if self.src[at.min(self.src.len())..]
            .iter()
            .all(|ch| ch.is_whitespace())
        {
            "unexpected end of input".to_owned()
        } else {
            format!("unexpected {:?}", self.src[at])
        }
    }

    // ----- HTML tags ----------------------------------------------------------

    fn html_tag_at(&self, index: usize) -> Option<Tag> {
        if self.char_at(index) != Some('<') {
            return None;
        }
        let mut at = index + 1;
        let closing = self.char_at(at) == Some('/');
        if closing {
            at += 1;
        }
        let name_start = at;
        if !self.char_at(at)?.is_ascii_alphabetic() {
            return None;
        }
        while self
            .char_at(at)
            .is_some_and(|ch| ch.is_ascii_alphanumeric())
        {
            at += 1;
        }
        let name = self.slice(name_start, at).to_ascii_lowercase();
        let after_name = self.char_at(at)?;
        if !(after_name.is_whitespace() || after_name == '/' || after_name == '>') {
            return None;
        }
        let mut attributes = Vec::new();
        loop {
            while self.char_at(at)?.is_whitespace() {
                at += 1;
            }
            match self.char_at(at)? {
                '>' => {
                    at += 1;
                    break;
                }
                '/' => {
                    at += 1;
                    continue;
                }
                _ => {}
            }
            let key_start = at;
            while self
                .char_at(at)
                .is_some_and(|ch| !ch.is_whitespace() && !matches!(ch, '=' | '>' | '/'))
            {
                at += 1;
            }
            let key = self.slice(key_start, at).to_ascii_lowercase();
            if !closing && !is_attribute_name(&key) {
                return None;
            }
            if at == key_start {
                at += 1;
                continue;
            }
            let mut probe = at;
            while self.char_at(probe)?.is_whitespace() {
                probe += 1;
            }
            let mut value = String::new();
            if self.char_at(probe) == Some('=') {
                at = probe + 1;
                while self.char_at(at)?.is_whitespace() {
                    at += 1;
                }
                let quote = self.char_at(at)?;
                if matches!(quote, '"' | '\'') {
                    let value_start = at + 1;
                    let close = self.src[value_start..].iter().position(|ch| *ch == quote)?;
                    value = self.slice(value_start, value_start + close);
                    at = value_start + close + 1;
                } else {
                    let value_start = at;
                    while self
                        .char_at(at)
                        .is_some_and(|ch| !ch.is_whitespace() && ch != '>')
                    {
                        at += 1;
                    }
                    value = self.slice(value_start, at);
                }
            }
            attributes.push((key, from_entities(&value)));
        }
        Some(Tag {
            name,
            closing,
            raw: self.slice(index, at),
            end: at,
            attributes,
        })
    }

    fn open_tag_here(&self, name: &str) -> Option<Tag> {
        self.html_tag_at(self.pos)
            .filter(|tag| !tag.closing && tag.name == name)
    }

    fn close_tag_at(&self, index: usize, name: &str) -> Option<usize> {
        // Reading the attributes of every other tag would take too long.
        let is_close = self.looking_at_from(index, "</")
            && name.chars().zip(index + 2..).all(|(ch, at)| {
                self.char_at(at)
                    .is_some_and(|c| c.eq_ignore_ascii_case(&ch))
            });
        if !is_close {
            return None;
        }
        self.html_tag_at(index)
            .filter(|tag| tag.closing && tag.name == name)
            .map(|tag| tag.end)
    }

    /// Whether the element is closed at `from` or later.
    fn closes_later(&self, name: &str, from: usize) -> bool {
        let mut last = self.last_close_tags.borrow_mut();
        let last = last.entry(name.to_owned()).or_insert_with(|| {
            (0..self.src.len())
                .rev()
                .find(|at| self.close_tag_at(*at, name).is_some())
        });
        last.is_some_and(|last| last >= from)
    }

    fn html_comment(&mut self) -> bool {
        if !self.looking_at("<!--") || !self.closings.occurs_from(&self.src, "-->", self.pos) {
            return false;
        }
        let mut at = self.pos + 4;
        while at + 2 < self.src.len() + 1 {
            if self.looking_at_from(at, "-->") {
                self.pos = at + 3;
                return true;
            }
            at += 1;
        }
        false
    }

    /// Raw text between an opening tag and its closing tag.
    fn text_in_tags(&mut self, name: &str) -> Option<String> {
        let tag = self.open_tag_here(name)?;
        if tag.self_closing() {
            self.pos = tag.end;
            return Some(String::new());
        }
        let start = tag.end;
        if !self.closes_later(name, start) {
            return None;
        }
        let mut at = start;
        while at < self.src.len() {
            if let Some(end) = self.close_tag_at(at, name) {
                self.pos = end;
                return Some(self.slice(start, at));
            }
            at += 1;
        }
        None
    }

    fn chars_in_tags(&mut self, name: &str) -> Option<String> {
        self.text_in_tags(name).map(|raw| inner_text(&raw))
    }

    fn inlines_in_tags(&mut self, name: &str) -> Option<Vec<Inline>> {
        let tag = self.open_tag_here(name)?;
        let mark = self.mark();
        if !tag.self_closing() && !self.closes_later(name, tag.end) {
            return None;
        }
        self.pos = tag.end;
        if tag.self_closing() {
            return Some(Vec::new());
        }
        let mut output = Vec::new();
        loop {
            if let Some(end) = self.close_tag_at(self.pos, name) {
                self.pos = end;
                return Some(trim(output));
            }
            match self.inline() {
                Some(inlines) => extend(&mut output, inlines),
                None => {
                    self.reset(mark);
                    return None;
                }
            }
        }
    }

    fn blocks_in_tags(&mut self, name: &str) -> Option<Vec<Block>> {
        let tag = self.open_tag_here(name)?;
        let mark = self.mark();
        self.pos = tag.end;
        if tag.self_closing() {
            return Some(Vec::new());
        }
        let mut output = Vec::new();
        loop {
            if self.blocks_closer(name) {
                return Some(output);
            }
            match self.block() {
                Ok(Some(blocks)) => output.extend(blocks),
                Ok(None) | Err(_) => {
                    self.reset(mark);
                    return None;
                }
            }
        }
    }

    fn blocks_closer(&mut self, name: &str) -> bool {
        let Some(tag) = self.html_tag_at(self.pos) else {
            return false;
        };
        if tag.closing && tag.name == name {
            self.pos = tag.end;
            return true;
        }
        name == "li"
            && ((!tag.closing && tag.name == "li")
                || (tag.closing && matches!(tag.name.as_str(), "ol" | "ul")))
    }

    // ----- blocks -------------------------------------------------------------

    fn many_blocks(&mut self) -> Result<Vec<Block>, TableFailure> {
        let mut output = Vec::new();
        while let Some(blocks) = self.block()? {
            output.extend(blocks);
        }
        Ok(output)
    }

    /// `many1 block`, where a table failure fails the enclosing rule.
    fn many1_blocks(&mut self) -> Option<Vec<Block>> {
        let mut output = Vec::new();
        let mut parsed = false;
        loop {
            match self.block() {
                Ok(Some(blocks)) => {
                    output.extend(blocks);
                    parsed = true;
                }
                Ok(None) => break,
                Err(_) => return None,
            }
        }
        parsed.then_some(output)
    }

    fn block(&mut self) -> Result<Option<Vec<Block>>, TableFailure> {
        if !self.enter() {
            return Ok(None);
        }
        let result = self.block_inner();
        self.state.depth -= 1;
        result
    }

    /// Track rule recursion; false once the nesting ceiling is reached.
    fn enter(&mut self) -> bool {
        if self.state.aborted.is_some() {
            return false;
        }
        if self.state.depth >= self.state.max_depth {
            self.state.aborted = Some(Abort::TooDeep);
            return false;
        }
        self.state.steps += 1;
        if self.state.steps > self.state.max_steps {
            self.state.aborted = Some(Abort::TooComplex);
            return false;
        }
        self.state.depth += 1;
        true
    }

    fn block_inner(&mut self) -> Result<Option<Vec<Block>>, TableFailure> {
        if self.pos >= self.src.len() {
            return Ok(None);
        }
        if self.blanklines() {
            return Ok(Some(Vec::new()));
        }
        if let Some(table) = self.table()? {
            return Ok(Some(vec![table]));
        }
        if let Some(header) = self.header() {
            return Ok(Some(vec![header]));
        }
        if let Some(end) = self.hrule_at(self.pos) {
            self.pos = end;
            return Ok(Some(vec![Block::HorizontalRule]));
        }
        if let Some(list) = self.ordered_list() {
            return Ok(Some(vec![list]));
        }
        if let Some(list) = self.bullet_list() {
            return Ok(Some(vec![list]));
        }
        if let Some(list) = self.definition_list() {
            return Ok(Some(vec![list]));
        }
        if self.comment_block() {
            return Ok(Some(Vec::new()));
        }
        if let Some(blocks) = self.preformatted() {
            return Ok(Some(blocks));
        }
        if let Some(blocks) = self.block_tag() {
            return Ok(Some(blocks));
        }
        if let Some(raw) = self.template() {
            return Ok(Some(vec![Block::RawBlock("mediawiki".into(), raw)]));
        }
        Ok(self.para())
    }

    fn blankline(&mut self) -> bool {
        let at = self.skip_spaces_from(self.pos);
        if self.char_at(at) == Some('\n') {
            self.pos = at + 1;
            true
        } else {
            false
        }
    }

    fn blanklines(&mut self) -> bool {
        if !self.blankline() {
            return false;
        }
        while self.blankline() {}
        true
    }

    /// `----` closes a line; unlike other block markers it is not anchored to
    /// column one (so it applies after a list marker or a block tag).
    fn hrule_at(&self, index: usize) -> Option<usize> {
        if !self.looking_at_from(index, "----") {
            return None;
        }
        let mut at = index + 4;
        while self.char_at(at) == Some('-') {
            at += 1;
        }
        (self.char_at(at) == Some('\n')).then_some(at + 1)
    }

    fn header(&mut self) -> Option<Block> {
        if !self.is_column_one(self.pos) || self.peek() != Some('=') {
            return None;
        }
        let mark = self.mark();
        let mut level = 0;
        while self.peek() == Some('=') {
            level += 1;
            self.pos += 1;
        }
        if level > 6 {
            self.reset(mark);
            return None;
        }
        let mut content = Vec::new();
        loop {
            if self.peek() == Some('=') {
                let run = self.src[self.pos..]
                    .iter()
                    .take_while(|ch| **ch == '=')
                    .count();
                if run >= level {
                    self.pos += level;
                    break;
                }
                self.reset(mark);
                return None;
            }
            match self.inline() {
                Some(inlines) => extend(&mut content, inlines),
                None => {
                    self.reset(mark);
                    return None;
                }
            }
        }
        let content = trim(content);
        let identifier = self.register_header(&content);
        Some(Block::Header(
            level as i64,
            Attr {
                identifier,
                classes: Vec::new(),
                key_values: Vec::new(),
            },
            content,
        ))
    }

    fn register_header(&mut self, content: &[Inline]) -> String {
        let options = self.state.dialect.identifiers;
        if !options.auto {
            return String::new();
        }
        let mut base = inline_list_to_identifier(options, content);
        if base.is_empty() {
            base = "section".to_owned();
        }
        let mut identifier = base.clone();
        // Many headings can have the same text.
        let numbers = &mut self.state.next_numbers;
        let mut number = numbers.get(&base).copied().unwrap_or(1);
        while self.state.used_identifiers.contains(&identifier) {
            identifier = format!("{base}-{number}");
            number += 1;
        }
        numbers.insert(base, number);
        self.state.used_identifiers.insert(identifier.clone());
        self.state.identifier_log.push(identifier.clone());
        if options.gfm {
            identifier
        } else {
            identifier.replace('-', "_")
        }
    }

    // ----- lists --------------------------------------------------------------

    /// `manyTill listChunk newline`: a line in which templates may span newlines.
    /// `<math>...</math>` spans also keep their newlines.
    fn list_line(&mut self) -> Option<String> {
        let mut line = String::new();
        loop {
            match self.peek()? {
                '\n' => {
                    self.pos += 1;
                    return Some(line);
                }
                ch => {
                    let start = self.pos;
                    if let Some(raw) = self.template() {
                        line.push_str(&raw);
                    } else if self.text_in_tags("math").is_some() {
                        line.push_str(&self.slice(start, self.pos));
                    } else {
                        line.push(ch);
                        self.pos += 1;
                    }
                }
            }
        }
    }

    fn list_item_body(&mut self, marker: char) -> Option<Vec<Block>> {
        let mark = self.mark();
        if self.peek() != Some(marker) {
            return None;
        }
        self.pos += 1;
        if self.peek().is_some_and(is_list_start_char) {
            self.reset(mark);
            return None;
        }
        self.skip_spaces();
        let Some(first) = self.list_line() else {
            self.reset(mark);
            return None;
        };
        let mut item = first;
        item.push('\n');
        loop {
            let line_start = self.pos;
            if self.peek() == Some(marker)
                && self.char_at(self.pos + 1).is_some_and(is_list_start_char)
            {
                self.pos += 1;
                if let Some(line) = self.list_line() {
                    item.push_str(&line);
                    item.push('\n');
                    continue;
                }
                self.pos = line_start;
            }
            break;
        }
        match self.sub_parse(&item, |parser| parser.many1_blocks()) {
            Some(blocks) => Some(first_para_to_plain(blocks)),
            None => {
                self.reset(mark);
                None
            }
        }
    }

    /// One `*`/`#`/`:` item. Bullet and ordered items are anchored to column
    /// one; definition (`:`) items are not, which is how `;term: def` and a
    /// leading `:` inside another item become definition lists.
    fn list_item(&mut self, marker: char) -> Option<Vec<Block>> {
        if marker != ':' && !self.is_column_one(self.pos) {
            return None;
        }
        let mark = self.mark();
        let mut extras = 0;
        while self.peek() == Some(marker)
            && self.char_at(self.pos + 1).is_some_and(is_list_start_char)
        {
            self.pos += 1;
            extras += 1;
        }
        if extras == 0 {
            return self.list_item_body(marker);
        }
        self.skip_spaces();
        let Some(first) = self.list_line() else {
            self.reset(mark);
            return None;
        };
        let mut item = first;
        item.push('\n');
        loop {
            let line_start = self.pos;
            let prefixed = (0..extras)
                .all(|offset| self.char_at(self.pos + offset) == Some(marker))
                && self
                    .char_at(self.pos + extras)
                    .is_some_and(is_list_start_char);
            if prefixed {
                self.pos += extras;
                if let Some(line) = self.list_line() {
                    item.push_str(&line);
                    item.push('\n');
                    continue;
                }
                self.pos = line_start;
            }
            break;
        }
        let items = self.sub_parse(&item, |parser| {
            let mut items = Vec::new();
            while let Some(item) = parser.list_item_body(marker) {
                items.push(item);
            }
            items
        });
        if items.is_empty() {
            self.reset(mark);
            return None;
        }
        Some(vec![match marker {
            '*' => Block::BulletList(items),
            '#' => Block::OrderedList(default_list_attributes(), items),
            _ => Block::DefinitionList(vec![(Vec::new(), items)]),
        }])
    }

    fn bullet_list(&mut self) -> Option<Block> {
        let mut items = Vec::new();
        while let Some(item) = self.list_item('*') {
            items.push(item);
        }
        if !items.is_empty() {
            return Some(Block::BulletList(items));
        }
        self.html_list("ul", '*')
            .map(|(_, items)| Block::BulletList(items))
    }

    fn ordered_list(&mut self) -> Option<Block> {
        let mut items = Vec::new();
        while let Some(item) = self.list_item('#') {
            items.push(item);
        }
        if !items.is_empty() {
            return Some(Block::OrderedList(default_list_attributes(), items));
        }
        let (tag, items) = self.html_list("ol", '#')?;
        let start = tag
            .attribute("start")
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(1);
        Some(Block::OrderedList(
            ListAttributes {
                start,
                ..default_list_attributes()
            },
            items,
        ))
    }

    fn html_list(&mut self, name: &str, marker: char) -> Option<(Tag, Vec<Vec<Block>>)> {
        let tag = self.open_tag_here(name)?;
        self.pos = tag.end;
        self.skip_whitespace();
        let mut items = Vec::new();
        loop {
            if let Some(item) = self.list_item(marker) {
                items.push(item);
            } else if let Some(item) = self.html_list_item() {
                items.push(item);
            } else {
                break;
            }
        }
        if let Some(end) = self.close_tag_at(self.pos, name) {
            self.pos = end;
        }
        Some((tag, items))
    }

    fn html_list_item(&mut self) -> Option<Vec<Block>> {
        let blocks = self.blocks_in_tags("li")?;
        self.skip_whitespace();
        Some(first_para_to_plain(blocks))
    }

    fn definition_list(&mut self) -> Option<Block> {
        let mut items = Vec::new();
        while let Some(item) = self.definition_item() {
            items.push(item);
        }
        (!items.is_empty()).then_some(Block::DefinitionList(items))
    }

    fn definition_item(&mut self) -> Option<(Vec<Inline>, Vec<Vec<Block>>)> {
        let mark = self.mark();
        let mut terms = Vec::new();
        let mut first = true;
        while let Some(term) = self.definition_term() {
            if !first {
                push(&mut terms, Inline::LineBreak);
            }
            first = false;
            extend(&mut terms, term);
        }
        let mut definitions = Vec::new();
        if terms.is_empty() {
            let colons = self.src[self.pos..]
                .iter()
                .take_while(|ch| **ch == ':')
                .count();
            if colons > 0 && self.looking_at_from(self.pos + colons, "<math>") {
                self.reset(mark);
                return None;
            }
        }
        while let Some(definition) = self.list_item(':') {
            definitions.push(definition);
        }
        if terms.is_empty() && definitions.is_empty() {
            self.reset(mark);
            return None;
        }
        Some((terms, definitions))
    }

    /// A `;` term on one line. When the term stops at `:`, the rest of the line
    /// is left for the (unanchored) definition item rule.
    fn definition_term(&mut self) -> Option<Vec<Inline>> {
        if !self.is_column_one(self.pos) || self.peek() != Some(';') {
            return None;
        }
        self.pos += 1;
        self.skip_spaces();
        // Inlines are read in place, so nested spans (emphasis, links, refs,
        // templates) may continue onto later lines; the term itself stops at
        // a top-level newline, `:`, or the first construct that is not inline.
        let mut term = Vec::new();
        while self.peek().is_some_and(|ch| ch != ':' && ch != '\n') {
            match self.inline() {
                Some(inlines) => extend(&mut term, inlines),
                None => break,
            }
        }
        if self.peek() == Some('\n') {
            self.pos += 1;
        }
        Some(trim(term))
    }

    // ----- other blocks -------------------------------------------------------

    fn comment_block(&mut self) -> bool {
        let start = self.pos;
        self.skip_whitespace();
        if self.html_comment() {
            true
        } else {
            self.pos = start;
            false
        }
    }

    fn preformatted(&mut self) -> Option<Vec<Block>> {
        if !self.is_column_one(self.pos) || self.peek() != Some(' ') {
            return None;
        }
        let mark = self.mark();
        self.pos += 1;
        let mut contents = Vec::new();
        let mut parsed = false;
        loop {
            if self.peek().is_some_and(is_space_char) {
                let mut spaces = String::new();
                while self.peek().is_some_and(is_space_char) {
                    spaces.push('\u{a0}');
                    self.pos += 1;
                }
                push(&mut contents, Inline::Str(spaces));
            } else if self.peek() == Some('\n') && self.char_at(self.pos + 1) == Some(' ') {
                self.pos += 2;
                push(&mut contents, Inline::LineBreak);
            } else if let Some(inlines) = self.preformatted_nowiki() {
                extend(&mut contents, inlines);
            } else if self.peek().is_some_and(|ch| ch != '\n') {
                match self.inline() {
                    Some(inlines) => extend(&mut contents, inlines),
                    None => break,
                }
            } else {
                break;
            }
            parsed = true;
        }
        if !parsed {
            self.reset(mark);
            return None;
        }
        let only_spaces = contents.iter().all(
            |inline| matches!(inline, Inline::Str(text) if text.chars().all(char::is_whitespace)),
        );
        if only_spaces {
            return Some(Vec::new());
        }
        Some(vec![Block::Para(encode(contents))])
    }

    fn preformatted_nowiki(&mut self) -> Option<Vec<Inline>> {
        let tag = self.open_tag_here("nowiki")?;
        let start = tag.end;
        let mut at = start;
        while at < self.src.len() {
            if let Some(end) = self.close_tag_at(at, "nowiki") {
                let raw: String = self
                    .slice(start, at)
                    .chars()
                    .map(|ch| if ch == ' ' { '\u{a0}' } else { ch })
                    .collect();
                self.pos = end;
                let mut output = Vec::new();
                for (index, line) in decode_entities(&raw).lines().enumerate() {
                    if index > 0 {
                        push(&mut output, Inline::LineBreak);
                    }
                    push(&mut output, Inline::Str(line.to_owned()));
                }
                return Some(output);
            }
            at += 1;
        }
        None
    }

    fn block_tag(&mut self) -> Option<Vec<Block>> {
        let tag = self.html_tag_at(self.pos)?;
        if !lexicon::is_block_tag(&tag.name) {
            return None;
        }
        if !tag.closing {
            match tag.name.as_str() {
                "blockquote" => {
                    return self
                        .blocks_in_tags("blockquote")
                        .map(|blocks| vec![Block::BlockQuote(blocks)]);
                }
                "pre" => {
                    return self
                        .text_in_tags("pre")
                        .map(|code| vec![Block::CodeBlock(Attr::empty(), trim_code(&code))]);
                }
                "syntaxhighlight" | "source" => {
                    let mut classes = Vec::new();
                    if let Some(language) = tag.attribute("lang") {
                        classes.push(language.to_owned());
                    }
                    if tag.attribute("line").is_some() {
                        classes.push("numberLines".to_owned());
                    }
                    let key_values = tag
                        .attribute("start")
                        .map(|start| vec![("startFrom".to_owned(), start.to_owned())])
                        .unwrap_or_default();
                    let name = tag.name.clone();
                    return self.text_in_tags(&name).map(|code| {
                        vec![Block::CodeBlock(
                            Attr {
                                identifier: String::new(),
                                classes,
                                key_values,
                            },
                            trim_code(&code),
                        )]
                    });
                }
                "haskell" => {
                    return self.text_in_tags("haskell").map(|code| {
                        vec![Block::CodeBlock(
                            Attr {
                                identifier: String::new(),
                                classes: vec!["haskell".into()],
                                key_values: Vec::new(),
                            },
                            trim_code(&code),
                        )]
                    });
                }
                "gallery" => return self.blocks_in_tags("gallery"),
                _ => {}
            }
        }
        self.pos = tag.end;
        if tag.name == "p" {
            return Some(Vec::new());
        }
        Some(vec![Block::RawBlock("html".into(), tag.raw)])
    }

    fn para(&mut self) -> Option<Vec<Block>> {
        let mut contents = self.inline()?;
        while let Some(inlines) = self.inline() {
            extend(&mut contents, inlines);
        }
        let contents = trim(contents);
        if contents
            .iter()
            .all(|inline| matches!(inline, Inline::Space))
        {
            return Some(Vec::new());
        }
        if let [Inline::Image(..)] = contents.as_slice() {
            let Some(Inline::Image(attr, caption, target)) = contents.into_iter().next() else {
                unreachable!("matched a single image");
            };
            let caption = if caption.is_empty() {
                Vec::new()
            } else {
                vec![Block::Plain(caption)]
            };
            return Some(vec![Block::Figure(
                Attr::empty(),
                Caption {
                    short: None,
                    long: caption,
                },
                vec![Block::Plain(vec![Inline::Image(attr, Vec::new(), target)])],
            )]);
        }
        Some(vec![Block::Para(contents)])
    }

    // ----- tables -------------------------------------------------------------

    fn table_start_at(&self, index: usize) -> Option<usize> {
        if !self.is_column_one(index) {
            return None;
        }
        let at = self.skip_spaces_from(index);
        self.looking_at_from(at, "{|").then_some(at + 2)
    }

    fn table_end_at(&self, index: usize) -> Option<usize> {
        if !self.is_column_one(index) {
            return None;
        }
        let at = self.skip_spaces_from(index);
        self.looking_at_from(at, "|}").then_some(at + 2)
    }

    fn cellsep_at(&self, index: usize) -> Option<usize> {
        let column_one = self.is_column_one(index);
        let at = self.skip_spaces_from(index);
        let mark = self.char_at(at).filter(|mark| matches!(mark, '|' | '!'))?;
        // In column one a single marker separates; elsewhere it must be
        // doubled (and a doubled marker in column one leaves the second
        // character as cell text).
        let end = if column_one {
            at + 1
        } else if self.char_at(at + 1) == Some(mark) {
            at + 2
        } else {
            return None;
        };
        (!matches!(self.char_at(end), Some('-' | '}'))).then_some(end)
    }

    fn rowsep_at(&mut self, index: usize) -> Option<usize> {
        if !self.is_column_one(index) {
            return None;
        }
        let at = self.skip_spaces_from(index);
        if !self.looking_at_from(at, "|-") {
            return None;
        }
        let saved = self.pos;
        self.pos = at + 2;
        while self.peek() == Some('-') {
            self.pos += 1;
        }
        self.parse_attributes();
        let terminated = self.blanklines();
        let end = self.pos;
        self.pos = saved;
        terminated.then_some(end)
    }

    fn parse_attributes(&mut self) -> Vec<(String, String)> {
        let mut attributes = Vec::new();
        while let Some(attribute) = self.parse_attribute() {
            attributes.push(attribute);
        }
        attributes
    }

    fn parse_attribute(&mut self) -> Option<(String, String)> {
        let start = self.pos;
        self.skip_spaces();
        let key_start = self.pos;
        while self
            .peek()
            .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'))
        {
            self.pos += 1;
        }
        let key = self.slice(key_start, self.pos);
        self.skip_spaces();
        if !key.starts_with(char::is_alphabetic) || !self.eat("=") {
            self.pos = start;
            return None;
        }
        self.skip_spaces();
        let value = if self.peek() == Some('"') {
            self.pos += 1;
            let value_start = self.pos;
            loop {
                match self.peek() {
                    Some('"') => break,
                    Some('\n') | None => {
                        self.pos = start;
                        return None;
                    }
                    Some(_) => self.pos += 1,
                }
            }
            let value = self.slice(value_start, self.pos);
            self.pos += 1;
            value
        } else {
            let value_start = self.pos;
            while self
                .peek()
                .is_some_and(|ch| !ch.is_whitespace() && ch != '|')
            {
                self.pos += 1;
            }
            if self.pos == value_start {
                self.pos = start;
                return None;
            }
            self.slice(value_start, self.pos)
        };
        Some((key, value))
    }

    fn table(&mut self) -> Result<Option<Block>, TableFailure> {
        let Some(after) = self.table_start_at(self.pos) else {
            return Ok(None);
        };
        self.pos = after;
        match self.table_rest() {
            Some(table) => Ok(Some(table)),
            None => Err(TableFailure { at: self.pos }),
        }
    }

    fn table_rest(&mut self) -> Option<Block> {
        let styles = self.parse_attributes();
        if !styles.is_empty() {
            self.skip_spaces();
            self.eat("|");
        }
        self.skip_spaces();
        if self.template().is_some() {
            self.skip_spaces();
        }
        self.blanklines();
        let width = styles
            .iter()
            .find(|(key, _)| key == "width")
            .map_or(1.0, |(_, value)| table::parse_width(value).unwrap_or(1.0));
        let caption = self.table_caption().unwrap_or_default();
        if let Some(end) = self.rowsep_at(self.pos) {
            self.pos = end;
        }
        // The reference probes for a header row with an untried lookahead, so
        // indentation that is not followed by `!` is a hard parse error.
        let header_probe = self.skip_spaces_from(self.pos);
        let has_header = self.char_at(header_probe) == Some('!');
        if !has_header && header_probe > self.pos {
            self.pos = header_probe;
            return None;
        }
        let mut rows = vec![self.table_row()];
        while let Some(end) = self.rowsep_at(self.pos) {
            self.pos = end;
            rows.push(self.table_row());
        }
        self.blanklines();
        let end = self.table_end_at(self.pos)?;
        self.pos = end;
        Some(table::build(ParsedTable {
            width,
            caption,
            has_header,
            rows,
        }))
    }

    fn table_caption(&mut self) -> Option<Vec<Inline>> {
        if !self.is_column_one(self.pos) {
            return None;
        }
        let at = self.skip_spaces_from(self.pos);
        if !self.looking_at_from(at, "|+") {
            return None;
        }
        self.pos = at + 2;
        let attributes_start = self.pos;
        let attributes = self.parse_attributes();
        let mut attributes_ok = false;
        if !attributes.is_empty() {
            self.skip_spaces();
            attributes_ok = self.eat("|") && self.blanklines();
        }
        if !attributes_ok {
            self.pos = attributes_start;
        }
        let mut caption = Vec::new();
        loop {
            if self.cellsep_at(self.pos).is_some() || self.rowsep_at(self.pos).is_some() {
                break;
            }
            match self.inline() {
                Some(inlines) => extend(&mut caption, inlines),
                None => break,
            }
        }
        Some(trim(caption))
    }

    fn table_row(&mut self) -> Vec<ParsedCell> {
        while self.html_comment() {}
        let mut cells = Vec::new();
        while let Some(cell) = self.table_cell() {
            cells.push(cell);
        }
        cells
    }

    /// A cell separator plus optional `key=value` attributes. Attributes must
    /// be closed by `|`; otherwise this is not a cell start at all, and the
    /// text stays part of the previous cell (or the row fails).
    fn cell_start_at(&mut self, index: usize) -> Option<(usize, Vec<(String, String)>)> {
        let after_separator = self.cellsep_at(index)?;
        let saved = self.pos;
        self.pos = self.skip_spaces_from(after_separator);
        let attributes = self.parse_attributes();
        let mut ok = true;
        if !attributes.is_empty() {
            self.skip_spaces();
            ok = self.eat("|");
        }
        let end = self.pos;
        self.pos = saved;
        ok.then_some((end, attributes))
    }

    fn table_cell(&mut self) -> Option<ParsedCell> {
        let mark = self.mark();
        let (start, attributes) = self.cell_start_at(self.pos)?;
        self.pos = start;
        self.skip_spaces();
        let mut content = String::new();
        while self.pos < self.src.len() {
            if self.cell_start_at(self.pos).is_some()
                || self.rowsep_at(self.pos).is_some()
                || self.table_end_at(self.pos).is_some()
            {
                break;
            }
            if self.table_start_at(self.pos).is_some() {
                let start = self.pos;
                match self.table() {
                    Ok(Some(_)) => {
                        content.push_str(&self.slice(start, self.pos));
                        continue;
                    }
                    Ok(None) | Err(_) => {
                        self.reset(mark);
                        return None;
                    }
                }
            }
            content.push(self.src[self.pos]);
            self.pos += 1;
        }
        match self.sub_parse(&content, |parser| parser.many_blocks()) {
            Ok(blocks) => Some(ParsedCell { attributes, blocks }),
            Err(_) => {
                self.reset(mark);
                None
            }
        }
    }

    // ----- inlines ------------------------------------------------------------

    fn inline(&mut self) -> Option<Vec<Inline>> {
        if !self.enter() {
            return None;
        }
        let result = self.inline_inner();
        self.state.depth -= 1;
        result
    }

    fn inline_inner(&mut self) -> Option<Vec<Inline>> {
        let ch = self.peek()?;
        if let Some(inlines) = self.whitespace() {
            return Some(inlines);
        }
        if ch.is_ascii_alphabetic() {
            if let Some(inlines) = self.url() {
                return Some(inlines);
            }
        }
        if let Some(inlines) = self.str_run() {
            return Some(inlines);
        }
        let rules: &[InlineRule<'s>] = match ch {
            '\'' => &[Self::strong, Self::emph],
            '"' => &[Self::double_quoted],
            '[' => &[Self::image, Self::internal_link, Self::external_link],
            ':' | '\\' => &[Self::math],
            '<' => &[Self::math, Self::inline_tag, Self::inline_html],
            '&' => &[Self::char_ref],
            '{' => &[Self::variable_inline, Self::template_inline],
            '_' => &[Self::behavior_switch],
            _ => &[],
        };
        for (index, rule) in rules.iter().enumerate() {
            // Failed attempts are remembered so unclosed nested constructs
            // (`[[a|[[a|...`, `<sup><sup>...`) cost polynomial, not
            // exponential, time. A rule's outcome depends only on the position,
            // the remaining emphasis nesting budget and the quotation state.
            let key = (
                (u32::from(ch) << 4) | (u32::from(self.state.in_quotes) << 3) | index as u32,
                self.pos,
                self.state.nesting_budget,
            );
            if self.failed.contains(&key) {
                continue;
            }
            if let Some(inlines) = rule(self) {
                return Some(inlines);
            }
            self.failed.insert(key);
        }
        self.special()
    }

    fn whitespace(&mut self) -> Option<Vec<Inline>> {
        match self.peek()? {
            ' ' | '\t' => {
                self.skip_spaces();
                Some(vec![Inline::Space])
            }
            '<' if self.html_comment() => Some(vec![Inline::Space]),
            '\n' if self.endline() => Some(vec![Inline::SoftBreak]),
            _ => None,
        }
    }

    fn endline(&mut self) -> bool {
        let next = self.pos + 1;
        match self.char_at(next) {
            Some(' ' | '\t' | '\n') => return false,
            Some(ch) if is_list_start_char(ch) => return false,
            _ => {}
        }
        if self.hrule_at(next).is_some() || self.table_start_at(next).is_some() {
            return false;
        }
        if self.char_at(next) == Some('=') {
            let mark = self.mark();
            self.pos = next;
            let header = self.header().is_some();
            self.reset(mark);
            if header {
                return false;
            }
        }
        self.pos = next;
        true
    }

    fn str_run(&mut self) -> Option<Vec<Inline>> {
        let start = self.pos;
        while self.peek().is_some_and(|ch| {
            !lexicon::SPECIAL_CHARS.contains(&ch) && !matches!(ch, ' ' | '\n' | '\t')
        }) {
            self.pos += 1;
        }
        (self.pos > start).then(|| vec![Inline::Str(self.slice(start, self.pos))])
    }

    fn special(&mut self) -> Option<Vec<Inline>> {
        let ch = self.peek()?;
        if !lexicon::SPECIAL_CHARS.contains(&ch) {
            return None;
        }
        if ch == '<' {
            if let Some(tag) = self.html_tag_at(self.pos) {
                if lexicon::ends_inline_run(&tag.name, tag.closing) {
                    return None;
                }
            }
        }
        self.pos += 1;
        Some(vec![Inline::Str(ch.to_string())])
    }

    /// Pandoc's `many1Till inline end`, which also fails when `end` matches
    /// immediately.
    fn many1_till(&mut self, mut end: impl FnMut(&mut Self) -> bool) -> Option<Vec<Inline>> {
        let lookahead = self.mark();
        let ends_here = end(self);
        self.reset(lookahead);
        if ends_here {
            return None;
        }
        let mut output = self.inline()?;
        loop {
            if end(self) {
                return Some(output);
            }
            extend(&mut output, self.inline()?);
        }
    }

    /// `manyTill inline end`.
    fn many_till(&mut self, mut end: impl FnMut(&mut Self) -> bool) -> Option<Vec<Inline>> {
        let mut output = Vec::new();
        loop {
            if end(self) {
                return Some(output);
            }
            extend(&mut output, self.inline()?);
        }
    }

    fn strong(&mut self) -> Option<Vec<Inline>> {
        if !self.looking_at("'''") || self.state.nesting_budget == 0 {
            return None;
        }
        let mark = self.mark();
        self.pos += 3;
        self.state.nesting_budget -= 1;
        let content = self.many1_till(|parser| parser.eat("'''"));
        self.state.nesting_budget += 1;
        match content {
            Some(content) => Some(vec![Inline::Strong(trim(content))]),
            None => {
                self.reset(mark);
                None
            }
        }
    }

    /// `smart` quotes; apostrophes stay as typed, since they are markup.
    fn double_quoted(&mut self) -> Option<Vec<Inline>> {
        if !self.state.dialect.smart
            || self.state.in_quotes
            || self
                .char_at(self.pos + 1)
                .is_none_or(|next| next.is_whitespace())
        {
            return None;
        }
        let mark = self.mark();
        self.pos += 1;
        self.state.in_quotes = true;
        let content = self.many1_till(|parser| parser.eat("\""));
        self.state.in_quotes = false;
        match content {
            Some(content) => Some(vec![Inline::Quoted(QuoteType::DoubleQuote, trim(content))]),
            None => {
                self.reset(mark);
                None
            }
        }
    }

    fn emph(&mut self) -> Option<Vec<Inline>> {
        if !self.looking_at("''") || self.state.nesting_budget == 0 {
            return None;
        }
        let mark = self.mark();
        self.pos += 2;
        self.state.nesting_budget -= 1;
        let content = self.many1_till(|parser| {
            let lookahead = parser.mark();
            let strong = parser.strong().is_some();
            parser.reset(lookahead);
            !strong && parser.eat("''")
        });
        self.state.nesting_budget += 1;
        match content {
            Some(content) => Some(vec![Inline::Emph(trim(content))]),
            None => {
                self.reset(mark);
                None
            }
        }
    }

    fn image(&mut self) -> Option<Vec<Inline>> {
        if !self.looking_at("[[") || !self.closings.occurs_from(&self.src, "]]", self.pos + 2) {
            return None;
        }
        let mark = self.mark();
        self.pos += 2;
        if !lexicon::IMAGE_NAMESPACES
            .iter()
            .any(|namespace| self.eat_ignoring_case(namespace))
        {
            self.reset(mark);
            return None;
        }
        let name_start = self.pos;
        while self.peek().is_some_and(|ch| !matches!(ch, '|' | ']')) {
            self.pos += 1;
        }
        if self.pos == name_start {
            self.reset(mark);
            return None;
        }
        let file = add_underscores(&self.slice(name_start, self.pos));
        while self.image_option() {}
        let dimensions = self.image_dimensions();
        while self.image_option() {}
        let caption = if self.eat("]]") {
            vec![Inline::Str(file.clone())]
        } else if self.eat("|") {
            match self.many_till(|parser| parser.eat("]]")) {
                Some(caption) => caption,
                None => {
                    self.reset(mark);
                    return None;
                }
            }
        } else {
            self.reset(mark);
            return None;
        };
        let key_values = match dimensions.as_slice() {
            [width] => vec![("width".to_owned(), width.clone())],
            [width, height] => vec![
                ("width".to_owned(), width.clone()),
                ("height".to_owned(), height.clone()),
            ],
            _ => Vec::new(),
        };
        let title = stringify(&caption);
        Some(vec![Inline::Image(
            Attr {
                identifier: String::new(),
                classes: Vec::new(),
                key_values,
            },
            caption,
            Target { url: file, title },
        )])
    }

    fn image_option(&mut self) -> bool {
        if self.peek() != Some('|') {
            return false;
        }
        let start = self.pos;
        self.pos += 1;
        let longest = lexicon::IMAGE_OPTIONS
            .iter()
            .filter(|option| self.looking_at(option))
            .max_by_key(|option| option.len());
        if let Some(option) = longest {
            self.pos += option.len();
            return true;
        }
        if self.eat("frame") {
            return true;
        }
        if let Some(option) = lexicon::IMAGE_VALUE_OPTIONS
            .iter()
            .find(|option| self.looking_at(option))
        {
            self.pos += option.len();
            while self.peek().is_some_and(|ch| !matches!(ch, '|' | ']')) {
                self.pos += 1;
            }
            return true;
        }
        self.pos = start;
        false
    }

    fn image_dimensions(&mut self) -> Vec<String> {
        if self.peek() != Some('|') {
            return Vec::new();
        }
        let start = self.pos;
        self.pos += 1;
        let mut parts = Vec::new();
        loop {
            let digits_start = self.pos;
            while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                self.pos += 1;
            }
            parts.push(self.slice(digits_start, self.pos));
            if !self.eat("x") {
                break;
            }
        }
        if self.eat("px") {
            parts
        } else {
            self.pos = start;
            Vec::new()
        }
    }

    fn internal_link(&mut self) -> Option<Vec<Inline>> {
        if !self.looking_at("[[") || !self.closings.occurs_from(&self.src, "]]", self.pos + 2) {
            return None;
        }
        let mark = self.mark();
        self.pos += 2;
        let name_start = self.pos;
        // The page name may span lines; it stops at the first `|` or `]`.
        while self.peek().is_some_and(|ch| !matches!(ch, '|' | ']')) {
            self.pos += 1;
        }
        let page = self
            .slice(name_start, self.pos)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let label = if self.eat("|") {
            let mut label = Vec::new();
            let mut parsed = false;
            while self.peek().is_some_and(|ch| ch != ']') {
                match self.inline() {
                    Some(inlines) => {
                        extend(&mut label, inlines);
                        parsed = true;
                    }
                    None => break,
                }
            }
            if parsed {
                label
            } else {
                let after_namespace = page.find(':').map_or("", |index| &page[index + 1..]);
                text(after_namespace)
            }
        } else {
            text(&page)
        };
        if !self.eat("]]") {
            self.reset(mark);
            return None;
        }
        let trail_start = self.pos;
        while self
            .peek()
            .is_some_and(|ch| ch.is_alphabetic() && !is_cjk(ch))
        {
            self.pos += 1;
        }
        let trail = self.slice(trail_start, self.pos);
        let title = stringify(&label);
        let mut content = label;
        if !trail.is_empty() {
            push(&mut content, Inline::Str(trail));
        }
        let link = Inline::Link(
            Attr {
                identifier: String::new(),
                classes: vec!["wikilink".into()],
                key_values: Vec::new(),
            },
            content,
            Target {
                url: add_underscores(&page),
                title,
            },
        );
        if page.starts_with("Category:") {
            self.state.categories.push(link);
            return Some(Vec::new());
        }
        Some(vec![link])
    }

    fn external_link(&mut self) -> Option<Vec<Inline>> {
        if self.peek() != Some('[') {
            return None;
        }
        let mark = self.mark();
        self.pos += 1;
        let Some((_, url)) = self.uri() else {
            self.reset(mark);
            return None;
        };
        let label = if self.peek().is_some_and(is_space_char) {
            self.skip_spaces();
            match self.many_till(|parser| parser.eat("]")) {
                Some(label) => trim(label),
                None => {
                    self.reset(mark);
                    return None;
                }
            }
        } else if self.eat("]") {
            let number = self.state.next_link_number;
            self.state.next_link_number += 1;
            vec![Inline::Str(number.to_string())]
        } else {
            self.reset(mark);
            return None;
        };
        Some(vec![Inline::Link(
            Attr::empty(),
            label,
            Target {
                url,
                title: String::new(),
            },
        )])
    }

    fn url(&mut self) -> Option<Vec<Inline>> {
        let (original, escaped) = self.uri()?;
        Some(vec![Inline::Link(
            Attr::empty(),
            vec![Inline::Str(original)],
            Target {
                url: escaped,
                title: String::new(),
            },
        )])
    }

    /// Pandoc's `uri`: a known scheme, then word characters, balanced brackets
    /// and interior punctuation; trailing punctuation is left as text.
    fn uri(&mut self) -> Option<(String, String)> {
        let start = self.pos;
        if !self.peek()?.is_ascii_alphabetic() {
            return None;
        }
        let mut at = self.pos;
        while self
            .char_at(at)
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-'))
        {
            at += 1;
        }
        let scheme = self.slice(self.pos, at);
        if self.char_at(at) != Some(':') || !is_registered_scheme(&scheme) {
            return None;
        }
        at += 1;
        if self
            .char_at(at)
            .is_some_and(|ch| matches!(ch, '*' | '_' | ']'))
        {
            return None;
        }
        self.pos = at;
        let mut body = String::new();
        loop {
            if let Some(chunk) = [('(', ')'), ('{', '}'), ('[', ']')]
                .iter()
                .find_map(|(open, close)| self.uri_chunk_between(*open, *close))
            {
                body.push_str(&chunk);
            } else if let Some(chunk) = self.uri_chunk() {
                body.push_str(&chunk);
            } else {
                break;
            }
        }
        if body.is_empty() {
            self.pos = start;
            return None;
        }
        if self.eat("/") {
            body.push('/');
        }
        let uri = from_entities(&format!("{scheme}:{body}"));
        let escaped = escape_uri(&uri);
        Some((uri, escaped))
    }

    fn uri_chunk_between(&mut self, open: char, close: char) -> Option<String> {
        if self.peek() != Some(open) {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        match self.uri_chunk() {
            Some(chunk) if self.peek() == Some(close) => {
                self.pos += 1;
                Some(format!("{open}{chunk}{close}"))
            }
            _ => {
                self.pos = start;
                None
            }
        }
    }

    fn uri_chunk(&mut self) -> Option<String> {
        let start = self.pos;
        while self.peek().is_some_and(is_uri_word_char) {
            self.pos += 1;
        }
        if self.pos > start {
            return Some(self.slice(start, self.pos));
        }
        match self.peek()? {
            ',' => {
                while self.peek() == Some(',') {
                    self.pos += 1;
                }
            }
            ch if !ch.is_whitespace() && ch != '<' && ch != '>' => self.pos += 1,
            _ => return None,
        }
        if self.peek().is_some_and(is_uri_word_char) {
            Some(self.slice(start, self.pos))
        } else {
            self.pos = start;
            None
        }
    }

    fn math(&mut self) -> Option<Vec<Inline>> {
        let start = self.pos;
        match self.peek()? {
            ':' => {
                while self.peek() == Some(':') {
                    self.pos += 1;
                }
                match self.text_in_tags("math") {
                    Some(tex) => Some(vec![Inline::Math(
                        MathType::DisplayMath,
                        tex.trim().to_owned(),
                    )]),
                    None => {
                        self.pos = start;
                        None
                    }
                }
            }
            '<' => self
                .text_in_tags("math")
                .map(|tex| vec![Inline::Math(MathType::InlineMath, tex.trim().to_owned())]),
            '\\' => {
                let (open, close, kind, multiline) = if self.looking_at("\\[") {
                    ("\\[", "\\]", MathType::DisplayMath, true)
                } else if self.looking_at("\\(") {
                    ("\\(", "\\)", MathType::InlineMath, false)
                } else {
                    return None;
                };
                let body_start = self.pos + open.len();
                if !self.closings.occurs_from(&self.src, close, body_start) {
                    return None;
                }
                let mut at = body_start;
                while at < self.src.len() {
                    if self.looking_at_from(at, close) {
                        self.pos = at + close.len();
                        let tex = self.slice(body_start, at);
                        return Some(vec![Inline::Math(kind, tex.trim().to_owned())]);
                    }
                    if !multiline && self.src[at] == '\n' {
                        break;
                    }
                    at += 1;
                }
                None
            }
            _ => None,
        }
    }

    fn inline_tag(&mut self) -> Option<Vec<Inline>> {
        let tag = self.html_tag_at(self.pos)?;
        if lexicon::ends_inline_run(&tag.name, tag.closing)
            || !lexicon::is_inline_rule_tag(&tag.name)
        {
            return None;
        }
        if !tag.closing {
            let span = |class: &str, inlines| {
                vec![Inline::Span(
                    Attr {
                        identifier: String::new(),
                        classes: vec![class.to_owned()],
                        key_values: Vec::new(),
                    },
                    inlines,
                )]
            };
            let code = |class: &str, text: String| {
                vec![Inline::Code(
                    Attr {
                        identifier: String::new(),
                        classes: vec![class.to_owned()],
                        key_values: Vec::new(),
                    },
                    text,
                )]
            };
            return match tag.name.as_str() {
                "ref" => self
                    .blocks_in_tags("ref")
                    .map(|blocks| vec![Inline::Note(single_para_to_plain(blocks))]),
                "nowiki" => self.nowiki(&tag),
                "br" => {
                    self.pos = tag.end;
                    self.blankline();
                    Some(vec![Inline::LineBreak])
                }
                "strike" | "del" => self
                    .inlines_in_tags(&tag.name)
                    .map(|inlines| vec![Inline::Strikeout(inlines)]),
                "sub" => self
                    .inlines_in_tags("sub")
                    .map(|inlines| vec![Inline::Subscript(inlines)]),
                "sup" => self
                    .inlines_in_tags("sup")
                    .map(|inlines| vec![Inline::Superscript(inlines)]),
                "code" => self.inlines_in_tags("code").map(encode),
                "tt" => {
                    let smart = std::mem::replace(&mut self.state.dialect.smart, false);
                    let contents = self.inlines_in_tags("tt");
                    self.state.dialect.smart = smart;
                    contents.map(encode)
                }
                "hask" => self.chars_in_tags("hask").map(|text| code("haskell", text)),
                "kbd" | "mark" => {
                    let class = tag.name.clone();
                    self.inlines_in_tags(&tag.name)
                        .map(|inlines| span(&class, inlines))
                }
                "samp" => self.chars_in_tags("samp").map(|text| code("sample", text)),
                "var" => self.chars_in_tags("var").map(|text| code("variable", text)),
                _ => {
                    self.pos = tag.end;
                    Some(vec![Inline::RawInline("html".into(), tag.raw)])
                }
            };
        }
        if !lexicon::is_raw_inline_tag(&tag.name) {
            return None;
        }
        self.pos = tag.end;
        Some(vec![Inline::RawInline("html".into(), tag.raw)])
    }

    fn nowiki(&mut self, tag: &Tag) -> Option<Vec<Inline>> {
        if tag.self_closing() {
            self.pos = tag.end;
            return Some(Vec::new());
        }
        let start = tag.end;
        if !self.closes_later("nowiki", start) {
            return None;
        }
        let mut at = start;
        while at < self.src.len() {
            if let Some(end) = self.close_tag_at(at, "nowiki") {
                let raw = self.slice(start, at);
                self.pos = end;
                return Some(text(&from_entities(&raw)));
            }
            at += 1;
        }
        None
    }

    fn inline_html(&mut self) -> Option<Vec<Inline>> {
        let tag = self.html_tag_at(self.pos)?;
        if lexicon::ends_inline_run(&tag.name, tag.closing)
            || !lexicon::is_raw_inline_tag(&tag.name)
        {
            return None;
        }
        self.pos = tag.end;
        Some(vec![Inline::RawInline("html".into(), tag.raw)])
    }

    fn char_ref(&mut self) -> Option<Vec<Inline>> {
        let (decoded, length) = character_reference(&self.src[self.pos..])?;
        self.pos += length;
        Some(vec![Inline::Str(decoded)])
    }

    fn variable(&mut self) -> Option<String> {
        if !self.looking_at("{{{") {
            return None;
        }
        let mut at = self.pos + 3;
        if !self.closings.occurs_from(&self.src, "}}}", at) {
            return None;
        }
        while at < self.src.len() {
            if self.looking_at_from(at, "}}}") {
                let raw = self.slice(self.pos, at + 3);
                self.pos = at + 3;
                return Some(raw);
            }
            at += 1;
        }
        None
    }

    fn template(&mut self) -> Option<String> {
        if !self.looking_at("{{") || !self.closings.occurs_from(&self.src, "}}", self.pos + 2) {
            return None;
        }
        let key = (TEMPLATE_RULE, self.pos, 0);
        if self.failed.contains(&key) {
            return None;
        }
        let result = self.template_uncached();
        if result.is_none() {
            self.failed.insert(key);
        }
        result
    }

    fn template_uncached(&mut self) -> Option<String> {
        let next = self.char_at(self.pos + 2)?;
        if next == '{' || !(next.is_alphabetic() || next.is_ascii_digit() || next == ':') {
            return None;
        }
        let start = self.pos;
        self.pos += 2;
        let mut raw = String::from("{{");
        loop {
            if self.eat("}}") {
                raw.push_str("}}");
                return Some(raw);
            }
            let Some(ch) = self.peek() else {
                self.pos = start;
                return None;
            };
            if let Some(nested) = self.template() {
                raw.push_str(&nested);
            } else if let Some(variable) = self.variable() {
                raw.push_str(&variable);
            } else if !matches!(ch, '{' | '}') {
                while self.peek().is_some_and(|ch| !matches!(ch, '{' | '}')) {
                    raw.push(self.src[self.pos]);
                    self.pos += 1;
                }
            } else {
                raw.push(ch);
                self.pos += 1;
            }
        }
    }

    fn variable_inline(&mut self) -> Option<Vec<Inline>> {
        self.variable()
            .map(|raw| vec![Inline::RawInline("mediawiki".into(), raw)])
    }

    fn template_inline(&mut self) -> Option<Vec<Inline>> {
        self.template()
            .map(|raw| vec![Inline::RawInline("mediawiki".into(), raw)])
    }

    fn behavior_switch(&mut self) -> Option<Vec<Inline>> {
        if !self.looking_at("__") {
            return None;
        }
        for word in lexicon::BEHAVIOR_SWITCHES {
            let marker = format!("__{word}__");
            if self.eat(&marker) {
                self.state.behavior_switches.push(word.to_ascii_lowercase());
                return Some(Vec::new());
            }
        }
        None
    }
}
