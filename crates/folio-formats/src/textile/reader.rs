//! Textile reader modeled on Pandoc 3.14's two-pass Textile parser.
//!
//! The first pass collects `fnN.` note bodies and `[name]url` link
//! definitions, replacing them with blank lines. The second pass parses the
//! remaining text into blocks with backtracking parsers whose order matches
//! the reference reader, so ambiguous input resolves the same way.
use super::category::{is_letter, is_letter_or_number, is_mark_or_connector};
use super::entities;
use super::html::{self, HtmlTag, TagKind, starts_with};
use crate::common::entities::reference_end;
use crate::extensions::Extensions;
use crate::md::parser::InlineCommands;
use crate::registry::{FormatError, FormatOptions, Reader};
use crate::tiki::identifiers::UniqueNames;
use folio_core::model::{
    Alignment, Attr, Block, Caption, Cell, ColumnSpec, Document, Inline, ListAttributes,
    ListNumberDelimiter, ListNumberStyle, QuoteType, Row, Table, TableBody, TableFoot, TableHead,
    Target,
};
use folio_core::resource::ConversionContext;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

const FORMAT: &str = "textile";

/// Nesting bound for notes and inline recursion so hostile input cannot
/// exhaust the stack. Pandoc itself does not terminate on self-referencing
/// notes; Folioforge leaves the over-deep reference as literal text.
const MAX_NOTE_DEPTH: usize = 8;
const MAX_INLINE_DEPTH: usize = 256;
const MAX_NORMALIZED_SOURCE_BYTES: usize = 128 * 1024 * 1024;

pub struct TextileReader;

impl Reader for TextileReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        _context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let input = std::str::from_utf8(source)
            .map_err(|error| FormatError::new(FORMAT, format!("input is not UTF-8: {error}")))?;
        if source.len() > MAX_NORMALIZED_SOURCE_BYTES {
            return Err(FormatError::new(
                FORMAT,
                "source exceeds the 128 MiB reader limit",
            ));
        }
        let mut document = read_with(input, TextileExtensions::from_options(options)?)?;
        if options.reading.strip_comments {
            crate::walk::strip_comments(&mut document.blocks);
        }
        Ok(document)
    }
}

/// Read Textile with Pandoc 3.14's default Textile extensions.
pub fn read(source: &str) -> Result<Document, FormatError> {
    read_with(source, TextileExtensions::default())
}

#[derive(Clone, Copy, Debug)]
struct TextileExtensions {
    tab_stop: usize,
    preserve_tabs: bool,
    smart: bool,
    old_dashes: bool,
    raw_tex: bool,
    auto_identifiers: bool,
    gfm_auto_identifiers: bool,
    ascii_identifiers: bool,
}

impl Default for TextileExtensions {
    fn default() -> Self {
        Self {
            tab_stop: 4,
            preserve_tabs: false,
            smart: true,
            old_dashes: true,
            raw_tex: false,
            auto_identifiers: true,
            gfm_auto_identifiers: false,
            ascii_identifiers: false,
        }
    }
}

impl TextileExtensions {
    fn from_options(options: &FormatOptions) -> Result<Self, FormatError> {
        let tab_stop = options.tab_stop.unwrap_or(4);
        if tab_stop == 0 {
            return Err(FormatError::new(
                FORMAT,
                "tab stop must be greater than zero",
            ));
        }
        let extensions = Extensions::of_reader(FORMAT, options)?;
        Ok(Self {
            tab_stop,
            preserve_tabs: options.preserve_tabs,
            smart: extensions.has("smart"),
            old_dashes: extensions.has("old_dashes"),
            raw_tex: extensions.has("raw_tex"),
            auto_identifiers: extensions.has("auto_identifiers"),
            gfm_auto_identifiers: extensions.has("gfm_auto_identifiers"),
            ascii_identifiers: extensions.has("ascii_identifiers"),
        })
    }
}

fn read_with(source: &str, extensions: TextileExtensions) -> Result<Document, FormatError> {
    let mut text = expand_tabs(
        &source.replace('\r', ""),
        extensions.tab_stop,
        extensions.preserve_tabs,
    )?;
    // The text ends in one empty line, however it was given.
    text.push_str(if text.ends_with('\n') { "\n" } else { "\n\n" });
    let chars: Vec<char> = text.chars().collect();
    let mut shared = Shared {
        extensions,
        notes: Vec::new(),
        keys: HashMap::new(),
        identifiers: UniqueNames::default(),
        identifier_log: Vec::new(),
        note_depth: 0,
        steps: chars.len().saturating_mul(16).saturating_add(200_000),
    };
    let second_pass = first_pass(&chars, &mut shared);
    let mut parser = Parser::new(second_pass, &mut shared);
    let blocks = parser.parse_blocks().map_err(|error| {
        // The first pass keeps one output line per source line, so line
        // numbers in the second-pass text match the source.
        let before = &parser.s[..error.position.min(parser.s.len())];
        let line = before.iter().filter(|c| **c == '\n').count() + 1;
        let column = before.iter().rev().take_while(|c| **c != '\n').count() + 1;
        FormatError::new(
            FORMAT,
            format!(
                "parse error at line {line}, column {column}: unexpected end of {}",
                error.context
            ),
        )
    })?;
    Ok(Document {
        api_version: vec![1, 23, 1, 2],
        blocks,
        ..Document::empty()
    })
}

/// Pandoc expands tabs at the selected stop unless literal tabs are requested.
fn expand_tabs(source: &str, tab_stop: usize, preserve_tabs: bool) -> Result<String, FormatError> {
    let mut out = String::with_capacity(source.len());
    let mut column = 0;
    for c in source.chars() {
        match c {
            '\t' if preserve_tabs => {
                out.push('\t');
                column += 1;
            }
            '\t' => {
                let width = tab_stop - column % tab_stop;
                if out.len().saturating_add(width) > MAX_NORMALIZED_SOURCE_BYTES {
                    return Err(FormatError::new(
                        FORMAT,
                        "normalized source exceeds the 128 MiB reader limit",
                    ));
                }
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                out.push(c);
                column = 0;
            }
            _ => {
                out.push(c);
                column += 1;
            }
        }
    }
    Ok(out)
}

struct Shared {
    extensions: TextileExtensions,
    /// Note bodies in registration order; a note that terminates another
    /// note's body registers first, as in Pandoc.
    notes: Vec<(String, String)>,
    keys: HashMap<String, String>,
    identifiers: UniqueNames,
    /// Identifiers in insertion order so backtracking can undo registrations.
    identifier_log: Vec<String>,
    note_depth: usize,
    /// How many more inline elements may be tried.
    steps: usize,
}

/// An unrecoverable parse failure, mirroring a Parsec error that consumed input.
#[derive(Debug)]
struct Fatal {
    position: usize,
    context: &'static str,
}

const MARKUP_CHARS: &str = "\\*#_@~-+^|%=[]&";
const STRING_BREAKERS: &str = " \t\n\r.,\"'?!;:<>«»„“”‚‘’()[]";

fn is_markup_char(c: char) -> bool {
    MARKUP_CHARS.contains(c)
}

fn is_word_boundary(c: char) -> bool {
    MARKUP_CHARS.contains(c) || STRING_BREAKERS.contains(c)
}

/// Haskell's `isSpace`: ASCII whitespace, no-break space and category Zs.
fn is_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'..='\r'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// Pandoc's `trim`, which only strips ASCII space, tab and line endings.
fn trim_ascii_space(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r'])
}

fn is_space_char(c: char) -> bool {
    c == ' ' || c == '\t'
}

// ---------------------------------------------------------------------------
// First pass: notes and reference keys.

fn blank_line_end(s: &[char], pos: usize) -> Option<usize> {
    let mut at = pos;
    while at < s.len() && is_space_char(s[at]) {
        at += 1;
    }
    (s.get(at) == Some(&'\n')).then_some(at + 1)
}

fn blank_lines_end(s: &[char], pos: usize) -> Option<(usize, usize)> {
    let mut at = blank_line_end(s, pos)?;
    let mut count = 1;
    while let Some(next) = blank_line_end(s, at) {
        at = next;
        count += 1;
    }
    Some((at, count))
}

/// Return the line starting at `pos` (without its newline) and the position after it.
fn any_line(s: &[char], pos: usize) -> Option<(String, usize)> {
    if pos >= s.len() {
        return None;
    }
    let mut at = pos;
    while at < s.len() && s[at] != '\n' {
        at += 1;
    }
    let line: String = s[pos..at].iter().collect();
    Some((line, if at < s.len() { at + 1 } else { at }))
}

fn first_pass(s: &[char], shared: &mut Shared) -> Vec<char> {
    let mut at = 0;
    while let Some(next) = blank_line_end(s, at) {
        at = next;
    }
    let mut out = String::new();
    while at < s.len() {
        if let Some((end, lines)) = note_block(s, at, shared) {
            out.extend(std::iter::repeat_n('\n', lines));
            at = end;
        } else if let Some(end) = reference_key(s, at, shared) {
            out.push('\n');
            at = end;
        } else if let Some((end, count)) = blank_lines_end(s, at) {
            out.extend(std::iter::repeat_n('\n', count));
            at = end;
        } else {
            while at < s.len() && blank_line_end(s, at).is_none() {
                let Some((line, next)) = any_line(s, at) else {
                    break;
                };
                out.push_str(&line);
                out.push('\n');
                at = next;
            }
        }
    }
    out.chars().collect()
}

/// `fnN.` note marker; returns the reference digits and the position after `.`.
fn note_marker(s: &[char], pos: usize) -> Option<(String, usize)> {
    let mut at = pos;
    while at < s.len() && is_space_char(s[at]) {
        at += 1;
    }
    if !starts_with(s, at, "fn") {
        return None;
    }
    at += 2;
    let digits_start = at;
    while at < s.len() && s[at].is_ascii_digit() {
        at += 1;
    }
    if s.get(at) != Some(&'.') {
        return None;
    }
    Some((s[digits_start..at].iter().collect(), at + 1))
}

/// Parse a note block, registering it (and any note that terminates it).
/// Returns the end position and the number of source lines consumed.
fn note_block(s: &[char], pos: usize, shared: &mut Shared) -> Option<(usize, usize)> {
    let registered = shared.notes.len();
    let result = note_block_inner(s, pos, shared);
    if result.is_none() {
        shared.notes.truncate(registered);
    }
    result
}

fn note_block_inner(s: &[char], pos: usize, shared: &mut Shared) -> Option<(usize, usize)> {
    let (reference, mut at) = note_marker(s, pos)?;
    if let Some(next) = blank_line_end(s, at) {
        at = next;
    }
    // many1Till anyLine (blanklines <|> noteBlock)
    if blank_lines_end(s, at).is_some() || lookahead_note_block(s, at, shared) {
        return None;
    }
    let mut lines = Vec::new();
    loop {
        let (line, next) = any_line(s, at)?;
        lines.push(line);
        at = next;
        if let Some((end, _)) = blank_lines_end(s, at) {
            at = end;
            break;
        }
        if let Some((end, _)) = note_block(s, at, shared) {
            at = end;
            break;
        }
    }
    let mut contents = String::new();
    for line in lines {
        contents.push_str(&line);
        contents.push('\n');
    }
    contents.push('\n');
    shared.notes.push((reference, contents));
    let consumed = s[pos..at].iter().filter(|c| **c == '\n').count();
    Some((at, consumed))
}

fn lookahead_note_block(s: &[char], pos: usize, shared: &mut Shared) -> bool {
    let registered = shared.notes.len();
    let found = note_block_inner(s, pos, shared).is_some();
    shared.notes.truncate(registered);
    found
}

fn reference_key(s: &[char], pos: usize, shared: &mut Shared) -> Option<usize> {
    if s.get(pos) != Some(&'[') {
        return None;
    }
    let mut at = pos + 1;
    let name_start = at;
    while at < s.len() && !matches!(s[at], ']' | ' ' | '\t' | '\n' | '\r') {
        at += 1;
    }
    if at == name_start || s.get(at) != Some(&']') {
        return None;
    }
    let name: String = s[name_start..at].iter().collect();
    at += 1;
    let destination_start = at;
    while at < s.len() && s[at] != '\n' {
        at += 1;
    }
    if at == destination_start || at >= s.len() {
        return None;
    }
    let destination: String = s[destination_start..at].iter().collect();
    shared.keys.insert(reference_key_name(&name), destination);
    Some(at + 1)
}

fn reference_key_name(name: &str) -> String {
    name.split(is_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// ---------------------------------------------------------------------------
// Inline sequence helpers mirroring pandoc-types' Inlines monoid.

fn push_inline(list: &mut Vec<Inline>, inline: Inline) {
    let Some(last) = list.last_mut() else {
        list.push(inline);
        return;
    };
    match (last, inline) {
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak, Inline::Space)
        | (Inline::LineBreak, Inline::Space)
        | (Inline::LineBreak, Inline::SoftBreak)
        | (Inline::SoftBreak, Inline::SoftBreak) => {}
        (last @ Inline::Space, inline @ (Inline::SoftBreak | Inline::LineBreak))
        | (last @ Inline::SoftBreak, inline @ Inline::LineBreak) => *last = inline,
        (Inline::Str(left), Inline::Str(right)) => left.push_str(&right),
        (Inline::Emph(left), Inline::Emph(right))
        | (Inline::Strong(left), Inline::Strong(right))
        | (Inline::Subscript(left), Inline::Subscript(right))
        | (Inline::Superscript(left), Inline::Superscript(right))
        | (Inline::Strikeout(left), Inline::Strikeout(right)) => left.extend(right),
        (_, inline) => list.push(inline),
    }
}

fn append_inlines(list: &mut Vec<Inline>, more: Vec<Inline>) {
    let mut more = more.into_iter();
    if let Some(first) = more.next() {
        push_inline(list, first);
        list.extend(more);
    }
}

/// Pandoc's `trimInlines`: drops edge spaces and soft breaks, keeping line breaks.
fn trim_inlines(mut list: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while list.last().is_some_and(is_space) {
        list.pop();
    }
    let leading = list.iter().take_while(|inline| is_space(inline)).count();
    list.drain(..leading);
    list
}

fn plain(inlines: Vec<Inline>) -> Vec<Block> {
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

fn attr_is_null(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.classes.is_empty() && attr.key_values.is_empty()
}

// ---------------------------------------------------------------------------
// Second pass parser.

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum QuoteContext {
    None,
    Single,
    Double,
}

#[derive(Clone, Copy)]
struct Mark {
    pos: usize,
    last_str: Option<usize>,
    quote: QuoteContext,
    identifiers: usize,
}

/// The text of a parser as a string, for the raw TeX in it.
struct TexSource {
    text: String,
    /// Where each character is in it.
    places: Vec<usize>,
    commands: InlineCommands,
}

struct Parser<'a> {
    s: Vec<char>,
    tex_source: OnceCell<TexSource>,
    pos: usize,
    /// Position just after the most recent string, for Pandoc's `notAfterString`.
    last_str: Option<usize>,
    quote: QuoteContext,
    /// Set when an unclosed `<tt>` consumed input; only a backtracking
    /// parser clears it, matching Parsec's consumed-error propagation.
    consumed_error: bool,
    depth: usize,
    /// Inline attempts known to fail at a position. Pandoc's parser is
    /// exponential on nested unclosed delimiters; remembering failures keeps
    /// the same results in polynomial time.
    failures: HashSet<FailureKey>,
    /// Failures that hit `MAX_INLINE_DEPTH` depend on the nesting depth, so
    /// they are remembered per depth.
    depth_failures: HashSet<(FailureKey, usize)>,
    /// Where a closing mark was looked for in vain.
    unclosed: HashMap<&'static str, std::ops::Range<usize>>,
    /// Where terms start that no definition follows. A paragraph of dashes
    /// would otherwise be read to its end from each of its lines.
    undefined_terms: HashSet<usize>,
    /// Count of inline parses refused by `MAX_INLINE_DEPTH`.
    depth_cutoffs: usize,
    shared: &'a mut Shared,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct FailureKey {
    pos: usize,
    parser: InlineParser,
    quote: QuoteContext,
    after_string: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum InlineParser {
    Markup(&'static str),
    Grouped,
    Link,
    DoubleQuoted,
    SingleQuoted,
}

type Attribute = fn(&mut Attr, String);

impl<'a> Parser<'a> {
    fn new(s: Vec<char>, shared: &'a mut Shared) -> Self {
        Self {
            s,
            tex_source: OnceCell::new(),
            pos: 0,
            last_str: None,
            quote: QuoteContext::None,
            consumed_error: false,
            depth: 0,
            failures: HashSet::new(),
            depth_failures: HashSet::new(),
            depth_cutoffs: 0,
            unclosed: HashMap::new(),
            undefined_terms: HashSet::new(),
            shared,
        }
    }

    /// Run `parse` on separate text, like Pandoc's `parseFromString'`.
    fn sub_parse<T>(&mut self, text: &str, parse: impl FnOnce(&mut Parser<'_>) -> T) -> T {
        let mut sub = Parser {
            s: text.chars().collect(),
            tex_source: OnceCell::new(),
            pos: 0,
            last_str: None,
            quote: self.quote,
            consumed_error: false,
            depth: self.depth,
            failures: HashSet::new(),
            depth_failures: HashSet::new(),
            depth_cutoffs: 0,
            unclosed: HashMap::new(),
            undefined_terms: HashSet::new(),
            shared: &mut *self.shared,
        };
        parse(&mut sub)
    }

    fn mark(&self) -> Mark {
        Mark {
            pos: self.pos,
            last_str: self.last_str,
            quote: self.quote,
            identifiers: self.shared.identifier_log.len(),
        }
    }

    fn reset(&mut self, mark: Mark) {
        self.pos = mark.pos;
        self.last_str = mark.last_str;
        self.quote = mark.quote;
        self.consumed_error = false;
        while self.shared.identifier_log.len() > mark.identifiers {
            if let Some(identifier) = self.shared.identifier_log.pop() {
                self.shared.identifiers.remove(&identifier);
            }
        }
    }

    /// Run `parse`, restoring all state when it fails (Parsec's `try`).
    fn attempt<T>(&mut self, parse: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let mark = self.mark();
        let result = parse(self);
        if result.is_none() {
            self.reset(mark);
        }
        result
    }

    /// `attempt`, skipping work already known to fail at this position. Check
    /// beforehand that the markup opens here: each failure is remembered.
    fn memo_attempt<T>(
        &mut self,
        parser: InlineParser,
        parse: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let key = FailureKey {
            pos: self.pos,
            parser,
            quote: self.quote,
            after_string: !self.not_after_string(),
        };
        if self.failures.contains(&key) || self.depth_failures.contains(&(key, self.depth)) {
            return None;
        }
        let cutoffs = self.depth_cutoffs;
        let result = self.attempt(parse);
        if result.is_none() {
            if self.depth_cutoffs == cutoffs {
                self.failures.insert(key);
            } else {
                self.depth_failures.insert((key, self.depth));
            }
        }
        result
    }

    /// Succeed when `parse` would succeed here, without consuming input.
    fn looking_at<T>(&mut self, parse: impl FnOnce(&mut Self) -> Option<T>) -> bool {
        let mark = self.mark();
        let found = parse(self).is_some();
        self.reset(mark);
        found
    }

    fn peek(&self) -> Option<char> {
        self.s.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.s.get(self.pos + offset).copied()
    }

    fn at_end(&self) -> bool {
        self.pos >= self.s.len()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_if(&mut self, predicate: impl Fn(char) -> bool) -> Option<char> {
        let c = self.peek().filter(|c| predicate(*c))?;
        self.pos += 1;
        Some(c)
    }

    fn eat_str(&mut self, text: &str) -> bool {
        if starts_with(&self.s, self.pos, text) {
            self.pos += text.chars().count();
            true
        } else {
            false
        }
    }

    fn not_after_string(&self) -> bool {
        self.last_str != Some(self.pos)
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(is_space_char) {
            self.pos += 1;
        }
    }

    fn blankline(&mut self) -> bool {
        match blank_line_end(&self.s, self.pos) {
            Some(end) => {
                self.pos = end;
                true
            }
            None => false,
        }
    }

    fn at_blankline(&self) -> bool {
        blank_line_end(&self.s, self.pos).is_some()
    }

    fn blanklines(&mut self) -> bool {
        match blank_lines_end(&self.s, self.pos) {
            Some((end, _)) => {
                self.pos = end;
                true
            }
            None => false,
        }
    }

    fn any_line(&mut self) -> Option<String> {
        let (line, next) = any_line(&self.s, self.pos)?;
        self.pos = next;
        Some(line)
    }

    /// Any character except a newline that starts a blank line.
    fn any_char_prime(&mut self) -> Option<char> {
        match self.peek()? {
            '\n' => {
                if blank_line_end(&self.s, self.pos + 1).is_some() {
                    None
                } else {
                    self.pos += 1;
                    Some('\n')
                }
            }
            c => {
                self.pos += 1;
                Some(c)
            }
        }
    }

    /// Pandoc's `enclosed`: start, no following whitespace, then one or more
    /// characters until `end`.
    /// The HTML tag or comment here. A comment that does not end is looked for
    /// only once.
    fn scan_tag(&mut self) -> Option<HtmlTag> {
        let is_comment = starts_with(&self.s, self.pos, "<!--");
        if is_comment && self.is_unclosed("-->") {
            return None;
        }
        let is_instruction = starts_with(&self.s, self.pos, "<?");
        if is_instruction && self.is_unclosed("?>") {
            return None;
        }
        let tag = html::scan(&self.s, self.pos);
        if tag.is_none() && is_comment {
            self.unclosed.insert("-->", self.pos..usize::MAX);
        } else if tag.is_none() && is_instruction && !self.s[self.pos..].contains(&'>') {
            self.unclosed.insert("?>", self.pos..usize::MAX);
        }
        tag
    }

    /// Whether `close` is known to be missing after this place.
    fn is_unclosed(&self, close: &str) -> bool {
        self.unclosed
            .get(close)
            .is_some_and(|looked_at| looked_at.contains(&self.pos))
    }

    fn enclosed(
        &mut self,
        start: char,
        end: char,
        content: impl Fn(&mut Self) -> Option<char>,
    ) -> Option<String> {
        self.attempt(|p| {
            if !p.eat(start) || p.peek().is_some_and(is_space) {
                return None;
            }
            let mut text = String::new();
            loop {
                if p.peek() == Some(end) {
                    if text.is_empty() {
                        return None;
                    }
                    p.pos += 1;
                    return Some(text);
                }
                text.push(content(p)?);
            }
        })
    }

    // -- Blocks -------------------------------------------------------------

    fn parse_blocks(&mut self) -> Result<Vec<Block>, Fatal> {
        let mut blocks = Vec::new();
        while !self.at_end() {
            match self.block()? {
                Some(mut parsed) => blocks.append(&mut parsed),
                None => {
                    return Err(Fatal {
                        position: self.pos,
                        context: if self.shared.steps == 0 {
                            "markup that is too ambiguous"
                        } else {
                            "block"
                        },
                    });
                }
            }
        }
        Ok(blocks)
    }

    fn block(&mut self) -> Result<Option<Vec<Block>>, Fatal> {
        let start = self.pos;
        let parsed = None
            .or_else(|| self.code_block_textile())
            .or_else(|| self.code_block_html())
            .or_else(|| self.header())
            .or_else(|| self.block_quote())
            .or_else(|| self.horizontal_rule())
            .or_else(|| self.comment_block())
            .or_else(|| self.any_list())
            .or_else(|| self.raw_html_block())
            .or_else(|| self.raw_tex_block())
            .or_else(|| self.table())
            .or_else(|| self.explicit_paragraph());
        if let Some(blocks) = parsed {
            return Ok(Some(blocks));
        }
        if let Some(para) = self.para()? {
            return Ok(Some(vec![para]));
        }
        if self.blanklines() {
            return Ok(Some(Vec::new()));
        }
        debug_assert_eq!(self.pos, start);
        Ok(None)
    }

    /// The length in characters of what `read` finds at a backslash here, and its
    /// text.
    fn raw_tex(
        &mut self,
        read: impl FnOnce(&InlineCommands, &str, usize) -> Option<usize>,
    ) -> Option<(usize, String)> {
        /// Characters looked at per step of the reader's budget.
        const CHARS_PER_STEP: usize = 64;
        if !self.shared.extensions.raw_tex || self.peek() != Some('\\') {
            return None;
        }
        // The end of an environment can be anywhere.
        if starts_with(&self.s, self.pos, "\\begin") {
            let steps = (self.s.len() - self.pos) / CHARS_PER_STEP;
            self.shared.steps = self.shared.steps.checked_sub(steps)?;
        }
        let TexSource {
            text,
            places,
            commands,
        } = self.tex_source.get_or_init(|| {
            let text: String = self.s.iter().collect();
            TexSource {
                places: text.char_indices().map(|(place, _)| place).collect(),
                commands: InlineCommands::new(&text),
                text,
            }
        });
        let start = places[self.pos];
        let length = read(commands, text, start)?;
        let end = places.partition_point(|place| *place < start + length);
        Some((end - self.pos, text[start..start + length].to_owned()))
    }

    fn raw_tex_block(&mut self) -> Option<Vec<Block>> {
        let (length, raw) = self.raw_tex(InlineCommands::textile_block_length)?;
        self.pos += length;
        self.whitespace();
        self.blanklines();
        Some(vec![Block::RawBlock("latex".into(), raw)])
    }

    fn raw_tex_inline(&mut self) -> Option<Vec<Inline>> {
        let (length, raw) = self.raw_tex(InlineCommands::textile_length)?;
        self.pos += length;
        Some(vec![Inline::RawInline("latex".into(), raw)])
    }

    fn code_block_textile(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            if !(p.eat_str("bc.") || p.eat_str("pre.")) {
                return None;
            }
            let extended = p.eat('.');
            if !p.eat(' ') {
                return None;
            }
            let mut lines = Vec::new();
            if extended {
                lines.push(p.any_line()?);
                while !p.at_extended_block_end() {
                    match p.any_line() {
                        Some(line) => lines.push(line),
                        None => break,
                    }
                }
            } else {
                while !p.blanklines() {
                    lines.push(p.any_line()?);
                }
            }
            let mut code = String::new();
            for line in lines {
                code.push_str(&line);
                code.push('\n');
            }
            let code = code.trim_end_matches('\n').to_owned();
            Some(vec![Block::CodeBlock(Attr::empty(), code)])
        })
    }

    fn at_extended_block_end(&mut self) -> bool {
        const STARTS: [&str; 14] = [
            "p",
            "table",
            "bq",
            "bc",
            "pre",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "pre",
            "###",
            "notextile",
        ];
        STARTS
            .iter()
            .any(|name| self.looking_at(|p| p.explicit_block_start(name)))
    }

    fn explicit_block_start(&mut self, name: &str) -> Option<Attr> {
        self.attempt(|p| {
            if !p.eat_str(name) {
                return None;
            }
            let attr = p.attributes()?;
            if !p.eat('.') {
                return None;
            }
            p.whitespace();
            p.endline();
            Some(attr)
        })
    }

    fn code_block_html(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            let tag = p.scan_tag()?;
            if tag.kind != TagKind::Open || tag.name != "pre" {
                return None;
            }
            if p.is_unclosed("</pre>") {
                return None;
            }
            p.pos += tag.len;
            let content_start = p.pos;
            loop {
                if let Some(close) = p.scan_tag()
                    && close.kind == TagKind::Close
                    && close.name == "pre"
                {
                    let mut content: String = p.s[content_start..p.pos].iter().collect();
                    p.pos += close.len;
                    if content.starts_with('\n') {
                        content.remove(0);
                    }
                    if content.ends_with('\n') {
                        content.pop();
                    }
                    return Some(vec![Block::CodeBlock(pre_attr(&tag), content)]);
                }
                if p.at_end() {
                    p.unclosed.insert("</pre>", content_start..usize::MAX);
                    return None;
                }
                p.pos += 1;
            }
        })
    }

    fn header(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            if !p.eat('h') {
                return None;
            }
            let level = p.eat_if(|c| ('1'..='6').contains(&c))?;
            let level = i64::from(level as u8 - b'0');
            let attr = p.attributes()?;
            if !p.eat('.') || !p.peek().is_some_and(is_space_char) {
                return None;
            }
            let inlines = trim_inlines(p.many_inlines()?);
            let attr = p.register_header(attr, &inlines);
            Some(vec![Block::Header(level, attr, inlines)])
        })
    }

    fn block_quote(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            if !p.eat_str("bq") {
                return None;
            }
            p.attributes()?;
            if !p.eat('.') || p.whitespace().is_none() {
                return None;
            }
            let para = p.para().ok()??;
            Some(vec![Block::BlockQuote(vec![para])])
        })
    }

    fn horizontal_rule(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            p.skip_spaces();
            let start = p.eat_if(|c| c == '-' || c == '*')?;
            for _ in 0..2 {
                p.skip_spaces();
                if !p.eat(start) {
                    return None;
                }
            }
            while p.eat_if(|c| c == start || is_space_char(c)).is_some() {}
            if !p.eat('\n') {
                return None;
            }
            p.blanklines();
            Some(vec![Block::HorizontalRule])
        })
    }

    fn comment_block(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            if !p.eat_str("###.") {
                return None;
            }
            while !p.blanklines() {
                p.any_line()?;
            }
            Some(Vec::new())
        })
    }

    fn any_list(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            let list = p.any_list_at_depth(1)?;
            p.blanklines().then_some(vec![list])
        })
    }

    fn any_list_at_depth(&mut self, depth: usize) -> Option<Block> {
        self.bullet_list_at_depth(depth)
            .or_else(|| self.ordered_list_at_depth(depth))
            .or_else(|| self.definition_list())
    }

    fn bullet_list_at_depth(&mut self, depth: usize) -> Option<Block> {
        let mut items = Vec::new();
        while let Some((_, item)) = self.list_item_at_depth('*', depth) {
            items.push(item);
        }
        (!items.is_empty()).then_some(Block::BulletList(items))
    }

    fn ordered_list_at_depth(&mut self, depth: usize) -> Option<Block> {
        let (start, first) = self.list_item_at_depth('#', depth)?;
        let mut items = vec![first];
        while let Some((_, item)) = self.list_item_at_depth('#', depth) {
            items.push(item);
        }
        Some(Block::OrderedList(
            ListAttributes {
                start: start.unwrap_or(1),
                style: ListNumberStyle::DefaultStyle,
                delimiter: ListNumberDelimiter::DefaultDelim,
            },
            items,
        ))
    }

    fn list_item_at_depth(
        &mut self,
        marker: char,
        depth: usize,
    ) -> Option<(Option<i64>, Vec<Block>)> {
        self.attempt(|p| {
            for _ in 0..depth {
                if !p.eat(marker) {
                    return None;
                }
            }
            let mut start = None;
            if marker == '#' {
                let mut number: Option<i64> = None;
                while let Some(digit) = p.eat_if(|c| c.is_ascii_digit()) {
                    let value = i64::from(digit as u8 - b'0');
                    number = Some(number.unwrap_or(0).wrapping_mul(10).wrapping_add(value));
                }
                start = number;
            }
            p.attributes()?;
            p.whitespace()?;
            let mut blocks = plain(p.many_inlines()?);
            if !p.eat('\n') {
                return None;
            }
            if let Some(sublist) = p.any_list_at_depth(depth + 1) {
                blocks.push(sublist);
            }
            Some((start, blocks))
        })
    }

    fn at_list_start(&mut self) -> bool {
        self.looking_at(|p| p.generic_list_start('*'))
            || self.looking_at(|p| p.generic_list_start('#'))
            || self.looking_at(|p| p.definition_list_start())
    }

    fn generic_list_start(&mut self, marker: char) -> Option<()> {
        if !self.eat(marker) {
            return None;
        }
        while self.eat(marker) {}
        if marker == '#' {
            while self.eat_if(|c| c.is_ascii_digit()).is_some() {}
        }
        self.whitespace().map(|_| ())
    }

    fn basic_definition_list_start(&mut self) -> Option<()> {
        if !self.eat('-') {
            return None;
        }
        self.whitespace()?;
        (self.peek() != Some('\n')).then_some(())
    }

    fn definition_list_start(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            p.basic_definition_list_start()?;
            let mut term = Vec::new();
            let mut first = true;
            loop {
                let at_end = p.attempt(|q| {
                    q.eat('\n').then_some(())?;
                    q.looking_at(|r| r.basic_definition_list_start())
                        .then_some(())
                });
                if at_end.is_some() || starts_with(&p.s, p.pos, ":=") {
                    if first {
                        return None;
                    }
                    break;
                }
                append_inlines(&mut term, p.inline()?);
                first = false;
            }
            Some(trim_inlines(term))
        })
    }

    fn definition_list(&mut self) -> Option<Block> {
        let mut items = Vec::new();
        while let Some(item) = self.definition_list_item() {
            items.push(item);
        }
        (!items.is_empty()).then_some(Block::DefinitionList(items))
    }

    fn definition_list_item(&mut self) -> Option<(Vec<Inline>, Vec<Vec<Block>>)> {
        if self.undefined_terms.contains(&self.pos) {
            return None;
        }
        self.attempt(|p| {
            let mut terms: Vec<Inline> = Vec::new();
            let mut starts = Vec::new();
            let mut start = p.pos;
            while let Some(term) = p.definition_list_start() {
                if !starts.is_empty() {
                    push_inline(&mut terms, Inline::LineBreak);
                }
                append_inlines(&mut terms, term);
                starts.push(std::mem::replace(&mut start, p.pos));
            }
            if starts.is_empty() || !p.eat_str(":=") {
                p.undefined_terms.extend(starts);
                return None;
            }
            p.whitespace();
            let definition = p.multiline_definition().or_else(|| p.inline_definition())?;
            Some((terms, vec![definition]))
        })
    }

    fn inline_definition(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            p.whitespace();
            let inlines = trim_inlines(p.many_inlines()?);
            p.eat('\n').then(|| plain(inlines))
        })
    }

    fn multiline_definition(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            p.whitespace();
            if !p.eat('\n') || p.is_unclosed("=:\n") {
                return None;
            }
            let start = p.pos;
            loop {
                if starts_with(&p.s, p.pos, "=:\n") {
                    if p.pos == start {
                        return None;
                    }
                    break;
                }
                if p.at_end() {
                    p.unclosed.insert("=:\n", start..p.pos);
                    return None;
                }
                p.pos += 1;
            }
            let mut text: String = p.s[start..p.pos].iter().collect();
            p.pos += 3;
            text.push_str("\n\n");
            p.sub_parse(&text, |sub| sub.parse_blocks()).ok()
        })
    }

    fn raw_html_block(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            p.skip_spaces();
            let tag = p.html_tag(HtmlTag::is_block)?;
            p.blanklines();
            Some(vec![Block::RawBlock("html".into(), tag)])
        })
    }

    fn at_raw_html_block(&mut self) -> bool {
        self.looking_at(|p| p.raw_html_block())
    }

    /// Consume one HTML tag accepted by `accept`, returning its source text.
    fn html_tag(&mut self, accept: fn(&HtmlTag) -> bool) -> Option<String> {
        let tag = self.scan_tag()?;
        if !accept(&tag) {
            return None;
        }
        let text = self.s[self.pos..self.pos + tag.len].iter().collect();
        self.pos += tag.len;
        Some(text)
    }

    fn table(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            let caption = p
                .attempt(|q| {
                    if !q.eat_str("table") {
                        return None;
                    }
                    q.attributes()?;
                    if !q.eat('.') {
                        return None;
                    }
                    let raw = q.any_line()?;
                    q.sub_parse(trim_ascii_space(&raw), |sub| sub.many_inlines())
                })
                .unwrap_or_default();
            let mut rows = Vec::new();
            while let Some(row) = p.table_row() {
                rows.push(row);
            }
            if rows.is_empty() || !p.blanklines() {
                return None;
            }
            Some(vec![Block::Table(Box::new(build_table(caption, rows)))])
        })
    }

    fn table_row(&mut self) -> Option<Vec<ParsedCell>> {
        self.attempt(|p| {
            while p.ignorable_row().is_some() {}
            p.attempt(|q| {
                q.attributes()?;
                if !q.eat('.') {
                    return None;
                }
                q.whitespace()
            });
            let mut cells = Vec::new();
            while let Some(cell) = p.table_cell() {
                cells.push(cell);
            }
            if cells.is_empty() || !p.eat('|') || !p.blankline() {
                return None;
            }
            Some(cells)
        })
    }

    fn ignorable_row(&mut self) -> Option<()> {
        self.attempt(|p| {
            if !p.eat('|') {
                return None;
            }
            p.eat_if(|c| ":^-~".contains(c))?;
            p.attributes()?;
            if !p.eat('.') {
                return None;
            }
            p.any_line().map(|_| ())
        })
    }

    fn table_cell(&mut self) -> Option<ParsedCell> {
        self.attempt(|p| {
            if !p.eat('|') {
                return None;
            }
            let (header, alignment) = p.cell_attributes().unwrap_or((false, Alignment::Default));
            if p.at_blankline() {
                return None;
            }
            let start = p.pos;
            loop {
                match p.peek() {
                    Some('|') | None => break,
                    Some('\n') => {
                        if blank_line_end(&p.s, p.pos + 1).is_some() {
                            break;
                        }
                        p.pos += 1;
                    }
                    Some(_) => p.pos += 1,
                }
            }
            let raw: String = p.s[start..p.pos].iter().collect();
            let raw = trim_ascii_space(&raw).to_owned();
            let mut blocks = p
                .sub_parse(&format!("{raw}\n\n"), |sub| sub.parse_blocks())
                .ok()?;
            if let [Block::Para(inlines)] = blocks.as_mut_slice() {
                blocks = vec![Block::Plain(std::mem::take(inlines))];
            }
            Some(ParsedCell {
                header,
                alignment,
                blocks,
            })
        })
    }

    fn cell_attributes(&mut self) -> Option<(bool, Alignment)> {
        self.attempt(|p| {
            let header = p.eat('_');
            p.attempt(|q| {
                q.eat_if(|c| c == '/' || c == '\\')?;
                q.eat_if(|c| c.is_ascii_digit())?;
                while q.eat_if(|c| c.is_ascii_digit()).is_some() {}
                Some(())
            });
            let alignment = match p.peek() {
                Some('<') => Alignment::Left,
                Some('>') => Alignment::Right,
                Some('=') => Alignment::Center,
                _ => Alignment::Default,
            };
            if alignment != Alignment::Default {
                p.pos += 1;
            }
            p.attributes()?;
            p.eat('.').then_some((header, alignment))
        })
    }

    fn explicit_paragraph(&mut self) -> Option<Vec<Block>> {
        self.attempt(|p| {
            let attr = p.explicit_block_start("p")?;
            let para = match p.para() {
                Ok(Some(para)) => para,
                Ok(None) => Block::Para(Vec::new()),
                Err(_) => return None,
            };
            Some(vec![if attr_is_null(&attr) {
                para
            } else {
                Block::Div(attr, vec![para])
            }])
        })
    }

    fn para(&mut self) -> Result<Option<Block>, Fatal> {
        let mark = self.mark();
        let mut inlines = Vec::new();
        let mut any = false;
        while let Some(parsed) = self.inline() {
            append_inlines(&mut inlines, parsed);
            any = true;
        }
        if self.consumed_error {
            // `code_tt` rewinds to the unclosed tag before flagging the error.
            let position = self.pos;
            self.reset(mark);
            return Err(Fatal {
                position,
                context: "paragraph inside the <tt> opened here",
            });
        }
        if !any {
            self.reset(mark);
            return Ok(None);
        }
        Ok(Some(Block::Para(trim_inlines(inlines))))
    }

    /// Pandoc's `many inline`; fails if an inline consumed input and failed.
    fn many_inlines(&mut self) -> Option<Vec<Inline>> {
        let mut inlines = Vec::new();
        while let Some(parsed) = self.inline() {
            append_inlines(&mut inlines, parsed);
        }
        (!self.consumed_error).then_some(inlines)
    }

    fn register_header(&mut self, mut attr: Attr, inlines: &[Inline]) -> Attr {
        let extensions = self.shared.extensions;
        if attr.identifier.is_empty() && extensions.auto_identifiers {
            let base = match inline_identifier(inlines, extensions) {
                identifier if identifier.is_empty() => "section".to_owned(),
                identifier => identifier,
            };
            let identifier = self.shared.identifiers.unique(&base);
            self.shared.identifier_log.push(identifier.clone());
            attr.identifier = identifier;
        } else if !attr.identifier.is_empty() && self.shared.identifiers.insert(&attr.identifier) {
            self.shared.identifier_log.push(attr.identifier.clone());
        }
        attr
    }

    // -- Attributes ---------------------------------------------------------

    /// Block and span attributes. An alignment marker followed by a space
    /// consumes input and fails, which fails the enclosing construct.
    fn attributes(&mut self) -> Option<Attr> {
        let mut attr = Attr::empty();
        let mark = self.mark();
        let alignment = if self.eat('=') {
            Some("center")
        } else if self.eat_str("<>") {
            Some("justify")
        } else if self.eat('>') {
            Some("right")
        } else if self.eat('<') {
            Some("left")
        } else {
            None
        };
        if let Some(alignment) = alignment {
            if self.peek().is_some_and(is_space_char) {
                self.reset(mark);
                return None;
            }
            add_style(&mut attr, format!("text-align:{alignment}"));
        }
        while let Some((apply, value)) = self.attribute() {
            apply(&mut attr, value);
        }
        Some(attr)
    }

    fn attribute(&mut self) -> Option<(Attribute, String)> {
        self.attempt(|p| {
            let parsed = p
                .class_id_attribute()
                .or_else(|| p.style_attribute())
                .or_else(|| {
                    p.enclosed('[', ']', |q| q.eat_if(char::is_alphanumeric))
                        .map(|lang| (add_lang as Attribute, lang))
                })?;
            if p.peek().is_some_and(is_space_char) {
                return None;
            }
            Some(parsed)
        })
    }

    fn style_attribute(&mut self) -> Option<(Attribute, String)> {
        self.attempt(|p| {
            if p.is_unclosed("{style}")
                || !p.eat('{')
                || p.peek().is_some_and(|ch| is_space(ch) || ch == '}')
            {
                return None;
            }
            let start = p.pos;
            let mut text = String::new();
            while !p.eat('}') {
                let Some(ch) = p.any_char_prime() else {
                    p.unclosed.insert("{style}", start..p.pos);
                    return None;
                };
                text.push(ch);
            }
            Some((add_style as Attribute, text))
        })
    }

    fn class_id_attribute(&mut self) -> Option<(Attribute, String)> {
        self.attempt(|p| {
            if p.is_unclosed("(class)") || !p.eat('(') {
                return None;
            }
            let start = p.pos;
            let mut text = String::new();
            loop {
                if p.eat(')') {
                    break;
                }
                let Some(ch) = p.any_char_prime() else {
                    p.unclosed.insert("(class)", start..p.pos);
                    return None;
                };
                text.push(ch);
            }
            Some((set_class_id as Attribute, text))
        })
    }

    // -- Inlines ------------------------------------------------------------

    fn inline(&mut self) -> Option<Vec<Inline>> {
        if self.at_end() {
            return None;
        }
        if self.depth >= MAX_INLINE_DEPTH {
            self.depth_cutoffs += 1;
            return None;
        }
        self.shared.steps = self.shared.steps.checked_sub(1)?;
        self.depth += 1;
        let result = self.inline_choice();
        self.depth -= 1;
        result
    }

    fn inline_choice(&mut self) -> Option<Vec<Inline>> {
        if let Some(parsed) = self.raw_tex_inline() {
            return Some(parsed);
        }
        if let Some(parsed) = self.str_inline() {
            return Some(parsed);
        }
        if let Some(parsed) = self.whitespace() {
            return Some(parsed);
        }
        if let Some(parsed) = self.endline() {
            return Some(parsed);
        }
        if let Some(parsed) = self.code_at() {
            return Some(parsed);
        }
        if let Some(parsed) = self.code_tt() {
            return Some(parsed);
        }
        if self.consumed_error {
            return None;
        }
        None.or_else(|| self.escaped_equals())
            .or_else(|| self.escaped_tag())
            .or_else(|| self.inline_markup())
            .or_else(|| self.simple_inline("%", MarkupKind::Span))
            .or_else(|| self.grouped_inline_markup())
            .or_else(|| self.raw_html_inline())
            .or_else(|| self.note())
            .or_else(|| self.link())
            .or_else(|| self.image())
            .or_else(|| self.mark_symbol())
            .or_else(|| self.character_reference())
            .or_else(|| self.smart_punctuation())
            .or_else(|| self.symbol())
    }

    fn str_inline(&mut self) -> Option<Vec<Inline>> {
        let base = self.hyphened_words()?;
        let mut text = base.clone();
        if base.chars().all(char::is_uppercase)
            && let Some(acronym) = self.enclosed('(', ')', Self::any_char_prime)
        {
            text = format!("{base} ({acronym})");
        }
        self.last_str = Some(self.pos);
        Some(vec![Inline::Str(text)])
    }

    fn hyphened_words(&mut self) -> Option<String> {
        let mut text = self.word_chunk()?;
        while let Some(chunk) = self.attempt(|p| {
            if !p.eat('-') {
                return None;
            }
            p.word_chunk()
        }) {
            text.push('-');
            text.push_str(&chunk);
        }
        Some(text)
    }

    fn word_chunk(&mut self) -> Option<String> {
        let first = self.peek().filter(|c| !is_word_boundary(*c))?;
        self.pos += 1;
        let mut text = String::from(first);
        loop {
            match self.peek() {
                Some(c) if !is_word_boundary(c) => {
                    text.push(c);
                    self.pos += 1;
                }
                Some(c)
                    if is_markup_char(c)
                        && self.peek_at(1).is_some_and(|next| !is_word_boundary(next))
                        && !self.at_note_reference() =>
                {
                    text.push(c);
                    self.pos += 1;
                }
                _ => break,
            }
        }
        Some(text)
    }

    fn whitespace(&mut self) -> Option<Vec<Inline>> {
        if !self.peek().is_some_and(is_space_char) {
            return None;
        }
        self.skip_spaces();
        Some(vec![Inline::Space])
    }

    fn endline(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            if !p.eat('\n') || p.at_blankline() || p.at_list_start() || p.at_raw_html_block() {
                return None;
            }
            Some(vec![Inline::LineBreak])
        })
    }

    fn code_at(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            if p.peek() != Some('@') || p.peek_at(1).is_some_and(is_space) {
                return None;
            }
            let code = p.enclosed('@', '@', Self::any_char_prime)?;
            Some(vec![Inline::Code(Attr::empty(), code)])
        })
    }

    /// `<tt>code</tt>`. An opening tag without a closing one before the end
    /// of the paragraph is a hard parse error in Pandoc 3.14.
    fn code_tt(&mut self) -> Option<Vec<Inline>> {
        let tag = self.scan_tag()?;
        if tag.kind != TagKind::Open || tag.name != "tt" || !tag.attrs.is_empty() {
            return None;
        }
        let mark = self.mark();
        self.pos += tag.len;
        let mut code = String::new();
        loop {
            if let Some(close) = self.scan_tag()
                && close.kind == TagKind::Close
                && close.name == "tt"
            {
                self.pos += close.len;
                return Some(vec![Inline::Code(Attr::empty(), code)]);
            }
            match self.any_char_prime() {
                Some(c) => code.push(c),
                None => {
                    self.reset(mark);
                    self.consumed_error = true;
                    return None;
                }
            }
        }
    }

    fn escaped_equals(&mut self) -> Option<Vec<Inline>> {
        self.escaped_between("==", "==")
    }

    fn escaped_tag(&mut self) -> Option<Vec<Inline>> {
        self.escaped_between("<notextile>", "</notextile>")
    }

    fn escaped_between(&mut self, open: &str, close: &'static str) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            if p.is_unclosed(close) || !p.eat_str(open) {
                return None;
            }
            let start = p.pos;
            let mut text = String::new();
            loop {
                if p.eat_str(close) {
                    return Some(vec![Inline::Str(text)]);
                }
                let Some(ch) = p.any_char_prime() else {
                    p.unclosed.insert(close, start..p.pos);
                    return None;
                };
                text.push(ch);
            }
        })
    }

    fn inline_markup(&mut self) -> Option<Vec<Inline>> {
        const MARKUP: [(&str, MarkupKind); 9] = [
            ("??", MarkupKind::Cite),
            ("**", MarkupKind::Strong),
            ("__", MarkupKind::Emph),
            ("*", MarkupKind::Strong),
            ("_", MarkupKind::Emph),
            ("+", MarkupKind::Underline),
            ("-", MarkupKind::Strikeout),
            ("^", MarkupKind::Superscript),
            ("~", MarkupKind::Subscript),
        ];
        MARKUP
            .iter()
            .find_map(|(border, kind)| self.simple_inline(border, *kind))
    }

    fn border(&mut self, border: &str) -> bool {
        if !self.eat_str(border) {
            return false;
        }
        // Strikeout's `-` must not be the start of a dash.
        !(border == "-" && self.peek() == Some('-'))
    }

    fn simple_inline(&mut self, border: &'static str, kind: MarkupKind) -> Option<Vec<Inline>> {
        if !starts_with(&self.s, self.pos, border) {
            return None;
        }
        self.memo_attempt(InlineParser::Markup(border), |p| {
            if !p.not_after_string() || !p.border(border) {
                return None;
            }
            if p.peek().is_some_and(|c| " \t\n\r".contains(c)) {
                return None;
            }
            let attr = p.attributes()?;
            let saved_quote = p.quote;
            p.quote = QuoteContext::Single;
            let mut body = Vec::new();
            loop {
                let after_space = p.pos > 0 && is_space_char(p.s[p.pos - 1]);
                if !after_space {
                    let mark = p.mark();
                    if p.border(border) {
                        if kind == MarkupKind::Span {
                            // A `%` span closes only before whitespace or the end.
                            if p.peek().is_none_or(is_space) {
                                break;
                            }
                        } else if p.peek().is_some_and(char::is_alphanumeric) {
                            // A closing border followed by a letter or digit
                            // aborts the markup.
                            return None;
                        } else {
                            break;
                        }
                    }
                    p.reset(mark);
                }
                if p.peek() == Some('\n') {
                    return None;
                }
                append_inlines(&mut body, p.inline()?);
            }
            p.quote = saved_quote;
            let body = trim_inlines(body);
            Some(vec![match kind {
                MarkupKind::Span => Inline::Span(attr, body),
                kind if attr_is_null(&attr) => kind.build(body),
                kind => kind.build(vec![Inline::Span(attr, body)]),
            }])
        })
    }

    fn grouped_inline_markup(&mut self) -> Option<Vec<Inline>> {
        if self.peek() != Some('[') {
            return None;
        }
        self.memo_attempt(InlineParser::Grouped, |p| {
            if !p.eat('[') {
                return None;
            }
            let mut result = p.whitespace().unwrap_or_default();
            let saved_quote = p.quote;
            p.quote = QuoteContext::Single;
            let markup = p.inline_markup();
            p.quote = saved_quote;
            append_inlines(&mut result, markup?);
            append_inlines(&mut result, p.whitespace().unwrap_or_default());
            p.eat(']').then_some(result)
        })
    }

    fn raw_html_inline(&mut self) -> Option<Vec<Inline>> {
        let tag = self.html_tag(HtmlTag::is_inline)?;
        Some(vec![Inline::RawInline("html".into(), tag)])
    }

    /// `[digits]` naming a collected note.
    fn note_reference_at(&self, pos: usize) -> Option<(String, usize)> {
        if self.s.get(pos) != Some(&'[') {
            return None;
        }
        let mut at = pos + 1;
        while self.s.get(at).is_some_and(char::is_ascii_digit) {
            at += 1;
        }
        if at == pos + 1 || self.s.get(at) != Some(&']') {
            return None;
        }
        let reference: String = self.s[pos + 1..at].iter().collect();
        Some((reference, at + 1))
    }

    fn note_body(&self, reference: &str) -> Option<String> {
        self.shared
            .notes
            .iter()
            .find(|(name, _)| name == reference)
            .map(|(_, body)| body.clone())
    }

    fn at_note_reference(&self) -> bool {
        self.shared.note_depth < MAX_NOTE_DEPTH
            && self
                .note_reference_at(self.pos)
                .is_some_and(|(reference, _)| self.note_body(&reference).is_some())
    }

    fn note(&mut self) -> Option<Vec<Inline>> {
        if self.shared.note_depth >= MAX_NOTE_DEPTH {
            return None;
        }
        let (reference, end) = self.note_reference_at(self.pos)?;
        let body = self.note_body(&reference)?;
        let mark = self.mark();
        self.shared.note_depth += 1;
        let blocks = self.sub_parse(&body, |sub| sub.parse_blocks());
        self.shared.note_depth -= 1;
        match blocks {
            Ok(blocks) => {
                self.pos = end;
                Some(vec![Inline::Note(blocks)])
            }
            Err(_) => {
                self.reset(mark);
                None
            }
        }
    }

    fn link(&mut self) -> Option<Vec<Inline>> {
        if !matches!(self.peek(), Some('[' | '"')) {
            return None;
        }
        self.memo_attempt(InlineParser::Link, |p| {
            let bracketed = p.eat('[');
            if !p.eat('"') || p.peek().is_some_and(|c| " \t\n\r".contains(c)) {
                return None;
            }
            let attr = p.attributes()?;
            let saved_quote = p.quote;
            p.quote = QuoteContext::Double;
            let mut name = Vec::new();
            let mut first = true;
            loop {
                if p.peek() == Some('"') {
                    if first {
                        return None;
                    }
                    p.pos += 1;
                    break;
                }
                append_inlines(&mut name, p.inline()?);
                first = false;
            }
            p.quote = saved_quote;
            let name = trim_inlines(name);
            if !p.eat(':') {
                return None;
            }
            let raw_url = if bracketed {
                p.url_until(|q| q.eat(']'))?
            } else {
                p.url_until(|q| q.at_link_url_stop())?
            };
            let name = if name == [Inline::Str("$".into())] {
                vec![Inline::Str(raw_url.clone())]
            } else {
                name
            };
            let url = p.resolve_url(raw_url);
            let link = Inline::Link(
                Attr::empty(),
                name,
                Target {
                    url,
                    title: String::new(),
                },
            );
            Some(vec![if attr_is_null(&attr) {
                link
            } else {
                Inline::Span(attr, vec![link])
            }])
        })
    }

    /// One or more URL characters (Pandoc's `nonspaceChar`: anything but
    /// ASCII space, tab and line endings) up to `stop`.
    fn url_until(&mut self, stop: impl Fn(&mut Self) -> bool) -> Option<String> {
        let mut url = String::new();
        loop {
            if !url.is_empty() && stop(self) {
                return Some(url);
            }
            if url.is_empty() && self.looking_at(|p| stop(p).then_some(())) {
                return None;
            }
            match self.peek() {
                None | Some(' ' | '\t' | '\n' | '\r') => return None,
                Some(c) => {
                    url.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    /// Lookahead ending an unbracketed URL: whitespace, end of input,
    /// brackets, or trailing punctuation before whitespace.
    fn at_link_url_stop(&mut self) -> bool {
        match self.peek() {
            None => true,
            Some(c) if is_space(c) => true,
            Some('[' | ']') => true,
            Some(c) if "!.,;:*".contains(c) => self.peek_at(1).is_none_or(is_space),
            Some(_) => false,
        }
    }

    fn resolve_url(&self, raw: String) -> String {
        self.shared
            .keys
            .get(&reference_key_name(&raw))
            .cloned()
            .unwrap_or(raw)
    }

    fn image(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            if !p.eat('!') || p.peek().is_some_and(is_space) {
                return None;
            }
            let mut attr = p.attributes()?;
            if let Some(index) = attr.key_values.iter().position(|(key, _)| key == "style") {
                let style = attr.key_values[index].1.clone();
                attr.key_values = pick_styles(&["width", "height"], &style);
            }
            let start = p.pos;
            while p
                .peek()
                .is_some_and(|c| !matches!(c, ' ' | '\t' | '\n' | '\r' | '!' | '('))
            {
                p.pos += 1;
            }
            if p.pos == start {
                return None;
            }
            let source: String = p.s[start..p.pos].iter().collect();
            let alt = p
                .attempt(|q| {
                    if q.is_unclosed(")") || !q.eat('(') {
                        return None;
                    }
                    let start = q.pos;
                    let mut text = String::new();
                    loop {
                        let Some(c) = q.peek() else {
                            q.unclosed.insert(")", start..q.pos);
                            return None;
                        };
                        match c {
                            ')' => {
                                q.pos += 1;
                                return Some(text);
                            }
                            c => {
                                text.push(c);
                                q.pos += 1;
                            }
                        }
                    }
                })
                .unwrap_or_default();
            if !p.eat('!') {
                return None;
            }
            let image = Inline::Image(
                attr,
                vec![Inline::Str(alt.clone())],
                Target {
                    url: source,
                    title: alt,
                },
            );
            let linked = p.attempt(|q| {
                if !q.eat(':') {
                    return None;
                }
                q.url_until(|r| r.at_link_url_stop())
            });
            Some(vec![match linked {
                Some(raw_url) => Inline::Link(
                    Attr::empty(),
                    vec![image],
                    Target {
                        url: p.resolve_url(raw_url),
                        title: String::new(),
                    },
                ),
                None => image,
            }])
        })
    }

    fn mark_symbol(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            if !p.eat('(') {
                return None;
            }
            let symbol = if p
                .attempt(|q| {
                    (q.eat_if(|c| c == 'T' || c == 't').is_some()
                        && q.eat_if(|c| c == 'M' || c == 'm').is_some()
                        && q.eat(')'))
                    .then_some(())
                })
                .is_some()
            {
                '\u{2122}'
            } else if p
                .attempt(|q| {
                    (q.eat_if(|c| c == 'R' || c == 'r').is_some() && q.eat(')')).then_some(())
                })
                .is_some()
            {
                '\u{ae}'
            } else if p.eat_if(|c| c == 'C' || c == 'c').is_some() && p.eat(')') {
                '\u{a9}'
            } else {
                return None;
            };
            Some(vec![Inline::Str(symbol.to_string())])
        })
    }

    fn character_reference(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            let c = p.character_reference_char()?;
            Some(vec![Inline::Str(c.to_string())])
        })
    }

    fn character_reference_char(&mut self) -> Option<char> {
        self.attempt(|p| {
            if !p.eat('&') {
                return None;
            }
            let start = p.pos;
            p.pos = reference_end(&p.s, start)? + 1;
            let name: String = p.s[start..p.pos - 1].iter().collect();
            entities::lookup(&name)
        })
    }

    fn smart_punctuation(&mut self) -> Option<Vec<Inline>> {
        if !self.shared.extensions.smart {
            return None;
        }
        self.double_quoted()
            .or_else(|| self.single_quoted())
            .or_else(|| self.apostrophe())
            .or_else(|| self.eat('"').then(|| vec![Inline::Str("\u{201d}".into())]))
            .or_else(|| self.dash())
            .or_else(|| {
                self.eat_str("...")
                    .then(|| vec![Inline::Str("\u{2026}".into())])
            })
    }

    fn quote_char(&mut self, ascii: char) -> bool {
        if self.eat(ascii) {
            return true;
        }
        self.attempt(|p| {
            let c = p.character_reference_char()?;
            (c == ascii).then_some(())
        })
        .is_some()
    }

    fn double_quoted(&mut self) -> Option<Vec<Inline>> {
        if self.quote == QuoteContext::Double || !self.not_after_string() {
            return None;
        }
        let opened = self.attempt(|p| {
            (p.quote_char('"') && !p.peek().is_some_and(|c| matches!(c, ' ' | '\t' | '\n')))
                .then_some(())
        });
        opened?;
        let quoted = self.memo_attempt(InlineParser::DoubleQuoted, |p| {
            let saved_quote = p.quote;
            p.quote = QuoteContext::Double;
            let mut content = Vec::new();
            loop {
                if p.quote_char('"') {
                    break;
                }
                append_inlines(&mut content, p.inline()?);
            }
            p.quote = saved_quote;
            Some(content)
        });
        Some(vec![match quoted {
            Some(content) => Inline::Quoted(QuoteType::DoubleQuote, content),
            None => Inline::Str("\u{201c}".into()),
        }])
    }

    fn single_quoted(&mut self) -> Option<Vec<Inline>> {
        if self.quote == QuoteContext::Single || !self.not_after_string() {
            return None;
        }
        let opened = self.attempt(|p| {
            (p.quote_char('\'') && !p.peek().is_some_and(|c| matches!(c, ' ' | '\t' | '\n')))
                .then_some(())
        });
        opened?;
        let quoted = self.memo_attempt(InlineParser::SingleQuoted, |p| {
            let saved_quote = p.quote;
            p.quote = QuoteContext::Single;
            let mut content = Vec::new();
            loop {
                if !content.is_empty() && p.single_quote_end() {
                    break;
                }
                if content.is_empty() && p.looking_at(|q| q.single_quote_end().then_some(())) {
                    return None;
                }
                append_inlines(&mut content, p.inline()?);
            }
            p.quote = saved_quote;
            Some(content)
        });
        Some(vec![match quoted {
            Some(content) => Inline::Quoted(QuoteType::SingleQuote, content),
            None => Inline::Str("\u{2019}".into()),
        }])
    }

    fn single_quote_end(&mut self) -> bool {
        self.attempt(|p| {
            (p.quote_char('\'') && !p.peek().is_some_and(char::is_alphanumeric)).then_some(())
        })
        .is_some()
    }

    fn apostrophe(&mut self) -> Option<Vec<Inline>> {
        (self.eat('\'') || self.eat('\u{2019}')).then(|| vec![Inline::Str("\u{2019}".into())])
    }

    fn dash(&mut self) -> Option<Vec<Inline>> {
        self.attempt(|p| {
            if p.shared.extensions.old_dashes {
                if !p.eat('-') {
                    return None;
                }
                if p.eat('-') {
                    Some("\u{2014}")
                } else if p.peek().is_some_and(|c| c.is_ascii_digit()) {
                    Some("\u{2013}")
                } else {
                    None
                }
            } else {
                if !p.eat_str("--") {
                    return None;
                }
                Some(if p.eat('-') { "\u{2014}" } else { "\u{2013}" })
            }
            .map(|dash| vec![Inline::Str(dash.into())])
        })
    }

    fn symbol(&mut self) -> Option<Vec<Inline>> {
        let c = self.peek()?;
        if c == '\n' || !is_word_boundary(c) || self.at_raw_html_block() {
            return None;
        }
        self.pos += 1;
        self.last_str = Some(self.pos);
        Some(vec![Inline::Str(c.to_string())])
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum MarkupKind {
    Cite,
    Strong,
    Emph,
    Underline,
    Strikeout,
    Superscript,
    Subscript,
    Span,
}

impl MarkupKind {
    fn build(self, body: Vec<Inline>) -> Inline {
        match self {
            Self::Cite => Inline::Cite(Vec::new(), body),
            Self::Strong => Inline::Strong(body),
            Self::Emph => Inline::Emph(body),
            Self::Underline => Inline::Underline(body),
            Self::Strikeout => Inline::Strikeout(body),
            Self::Superscript => Inline::Superscript(body),
            Self::Subscript => Inline::Subscript(body),
            Self::Span => Inline::Span(Attr::empty(), body),
        }
    }
}

fn add_style(attr: &mut Attr, style: String) {
    let previous = attr
        .key_values
        .iter()
        .filter(|(key, _)| key == "style")
        .map(|(_, value)| value.as_str())
        .collect::<String>();
    attr.key_values.retain(|(key, _)| key != "style");
    attr.key_values
        .insert(0, ("style".into(), format!("{style};{previous}")));
}

fn add_lang(attr: &mut Attr, lang: String) {
    attr.key_values.insert(0, ("lang".into(), lang));
}

/// `(class class #id)`: the last word names the identifier when it starts with `#`.
fn set_class_id(attr: &mut Attr, text: String) {
    let mut words: Vec<String> = text
        .split(is_space)
        .filter(|word| !word.is_empty())
        .rev()
        .map(str::to_owned)
        .collect();
    attr.identifier.clear();
    if let Some(identifier) = words.first().and_then(|word| word.strip_prefix('#')) {
        attr.identifier = identifier.to_owned();
        words.remove(0);
    }
    attr.classes = words;
}

/// Keep only the CSS properties in `properties`, as Pandoc's `pickStylesToKVs`.
fn pick_styles(properties: &[&str], style: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = style.chars().collect();
    let mut at = 0;
    let mut rules = Vec::new();
    loop {
        let start = at;
        while at < chars.len() && chars[at] != ':' {
            at += 1;
        }
        if at >= chars.len() {
            if at > start {
                // A property without a colon is a CSS parse failure.
                return Vec::new();
            }
            break;
        }
        let property: String = chars[start..at].iter().collect();
        at += 1;
        let value_start = at;
        while at < chars.len() && chars[at] != ':' && chars[at] != ';' {
            at += 1;
        }
        let value: String = chars[value_start..at].iter().collect();
        if chars.get(at) == Some(&';') {
            at += 1;
        }
        while at < chars.len() && matches!(chars[at], ' ' | '\t' | '\n' | '\r') {
            at += 1;
        }
        rules.push((
            trim_ascii_space(&property).to_owned(),
            trim_ascii_space(&value).to_owned(),
        ));
    }
    if rules.is_empty() {
        return Vec::new();
    }
    rules
        .into_iter()
        .filter(|(property, _)| properties.contains(&property.as_str()))
        .collect()
}

fn pre_attr(tag: &HtmlTag) -> Attr {
    let mut attr = Attr::empty();
    for (key, value) in &tag.attrs {
        match key.as_str() {
            "id" => {
                if attr.identifier.is_empty() {
                    attr.identifier = value.clone();
                }
            }
            "class" => {
                if attr.classes.is_empty() {
                    attr.classes = value
                        .split(is_space)
                        .filter(|word| !word.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
            }
            _ => attr.key_values.push((key.clone(), value.clone())),
        }
    }
    attr
}

struct ParsedCell {
    header: bool,
    alignment: Alignment,
    blocks: Vec<Block>,
}

fn alignment_rank(alignment: Alignment) -> u8 {
    match alignment {
        Alignment::Left => 0,
        Alignment::Right => 1,
        Alignment::Center => 2,
        Alignment::Default => 3,
    }
}

fn build_table(caption: Vec<Inline>, rows: Vec<Vec<ParsedCell>>) -> Table {
    let mut rows = rows.into_iter();
    let first = rows.next().unwrap_or_default();
    let (headers, body): (Vec<ParsedCell>, Vec<Vec<ParsedCell>>) =
        if first.iter().any(|cell| cell.header) {
            (first, rows.collect())
        } else {
            (Vec::new(), std::iter::once(first).chain(rows).collect())
        };
    let columns = std::iter::once(&headers)
        .chain(body.iter())
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    let alignments: Vec<Alignment> = (0..columns)
        .map(|column| {
            std::iter::once(&headers)
                .chain(body.iter())
                .filter_map(|row| row.get(column))
                .map(|cell| cell.alignment)
                .min_by_key(|alignment| alignment_rank(*alignment))
                .unwrap_or(Alignment::Default)
        })
        .collect();
    let to_row = |cells: Vec<ParsedCell>| {
        let mut cells: Vec<Cell> = cells
            .into_iter()
            .map(|cell| simple_cell(cell.blocks))
            .collect();
        let filled = crate::table_fill::row_width(cells.len(), columns);
        cells.resize_with(filled, || simple_cell(Vec::new()));
        Row {
            attr: Attr::empty(),
            cells,
        }
    };
    let head_rows = if headers.is_empty() {
        Vec::new()
    } else {
        vec![to_row(headers)]
    };
    Table {
        attr: Attr::empty(),
        caption: Caption {
            short: None,
            long: plain(caption),
        },
        columns: alignments
            .into_iter()
            .map(|alignment| ColumnSpec {
                alignment,
                width: None,
            })
            .collect(),
        head: TableHead {
            attr: Attr::empty(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::empty(),
            row_head_columns: 0,
            intermediate_head: Vec::new(),
            body_rows: body.into_iter().map(to_row).collect(),
        }],
        foot: TableFoot {
            attr: Attr::empty(),
            rows: Vec::new(),
        },
    }
}

fn simple_cell(blocks: Vec<Block>) -> Cell {
    Cell {
        attr: Attr::empty(),
        alignment: Alignment::Default,
        row_span: 1,
        column_span: 1,
        blocks,
    }
}

// ---------------------------------------------------------------------------
// Identifiers.

fn stringify(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                out.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => stringify(children, out),
            Inline::Quoted(QuoteType::SingleQuote, children) => {
                out.push('\u{2018}');
                stringify(children, out);
                out.push('\u{2019}');
            }
            Inline::Quoted(QuoteType::DoubleQuote, children) => {
                out.push('\u{201c}');
                stringify(children, out);
                out.push('\u{201d}');
            }
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

/// Pandoc's `inlineListToIdentifier`: build the identifier, optionally fold
/// it to ASCII, then (outside GFM mode) drop everything before the first letter.
fn inline_identifier(inlines: &[Inline], extensions: TextileExtensions) -> String {
    let mut text = String::new();
    stringify(inlines, &mut text);
    // GitHub spells emoji by their names, which also are ASCII.
    let text = if extensions.gfm_auto_identifiers || extensions.ascii_identifiers {
        crate::common::emoji::spell_aliases(&text)
    } else {
        text.into()
    };
    let lower = text.to_lowercase();
    let identifier: String = if extensions.gfm_auto_identifiers {
        lower
            .chars()
            .map(|c| if is_space(c) { '-' } else { c })
            .filter(|c| {
                is_letter_or_number(*c) || *c == '-' || *c == '_' || is_mark_or_connector(*c)
            })
            .collect()
    } else {
        let filtered: String = lower
            .chars()
            .filter(|c| is_space(*c) || is_letter_or_number(*c) || matches!(c, '_' | '-' | '.'))
            .collect();
        filtered
            .split(is_space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    };
    let identifier = if extensions.ascii_identifiers {
        identifier.chars().filter_map(super::ascii::fold).collect()
    } else {
        identifier
    };
    if extensions.gfm_auto_identifiers {
        identifier
    } else {
        identifier
            .trim_start_matches(|c: char| !is_letter(c))
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(source: &str) -> Vec<Block> {
        read(source).expect("textile parses").blocks
    }

    #[test]
    fn closing_delimiter_after_space_does_not_close() {
        assert_eq!(
            blocks("*a * b*"),
            vec![Block::Para(vec![Inline::Strong(vec![
                Inline::Str("a".into()),
                Inline::Space,
                Inline::Str("*".into()),
                Inline::Space,
                Inline::Str("b".into()),
            ])])]
        );
    }

    #[test]
    fn self_referencing_note_terminates() {
        let parsed = blocks("fn1. see [1] again\n\nx[1]\n");
        assert!(matches!(parsed.as_slice(), [Block::Para(_)]));
    }

    #[test]
    fn unclosed_tt_is_a_parse_error() {
        let error = read("a <tt>b\n").unwrap_err();
        assert!(error.message.contains("unexpected"), "{error}");
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let source = "[".repeat(10_000) + &"*a*".repeat(10) + &"]".repeat(10_000);
        assert!(read(&source).is_ok());
    }
}
