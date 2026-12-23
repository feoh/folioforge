//! RTF reader.
//!
//! RTF has no block structure of its own: a paragraph takes its kind from the
//! properties in force where its first text appears. The reader therefore keeps
//! a flat run of formatted text and decides what it is when a paragraph, table
//! cell or note ends.
use super::FORMAT;
use super::charset::Charset;
use super::tokens::{Token, tokenize};
use crate::registry::{FormatError, FormatOptions, Reader};
use folio_core::model::{
    Attr, Block, DiagnosticCode, Document, Inline, ListAttributes, ListNumberDelimiter,
    ListNumberStyle, MediaReference, MediaStore, MetaValue, Target,
};
use folio_core::resource::ConversionContext;
use sha1::{Digest, Sha1};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;

mod inlines;
mod tables;

use inlines::{ends_paragraph, format_segments, trim_spaces, without_common_emphasis};
use tables::TableStack;

/// Style replay and nested destinations can revisit input, so total work is
/// bounded separately from the size of the source.
const BASE_WORK: usize = 20_000_000;
const WORK_PER_BYTE: usize = 8;
/// The cost of a segment that a style adds, which stays in memory.
const STYLE_TEXT_WORK: usize = 64;
/// Each list level adds two levels to the document tree.
const MAX_LIST_DEPTH: usize = 200;

/// Destinations whose contents never reach the document.
const IGNORED_DESTINATIONS: &[&str] = &[
    "colorschememapping",
    "colortbl",
    "datastore",
    "filetbl",
    "footer",
    "footerf",
    "footerl",
    "footerr",
    "header",
    "headerf",
    "headerl",
    "headerr",
    "latentstyles",
    "nonesttables",
    "pict",
    "pntxta",
    "pntxtb",
    "revtbl",
    "themedata",
    "wgrffmtfilter",
    "xmlnstbl",
];

const METADATA_DESTINATIONS: &[&str] = &[
    "author",
    "category",
    "comment",
    "company",
    "doccomm",
    "generator",
    "hlinkbase",
    "keywords",
    "manager",
    "operator",
    "subject",
    "title",
];

pub struct RtfReader;

impl Reader for RtfReader {
    fn supports_extension(&self, name: &str) -> bool {
        name == "east_asian_line_breaks"
    }

    fn read(
        &self,
        source: &[u8],
        _options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        context
            .check_input_size(source.len())
            .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        let text = decode_source(source, context);
        let tokens = tokenize(&text)?;
        let mut reader = Interpreter::new(&tokens, context);
        reader.work_limit = BASE_WORK + source.len().saturating_mul(WORK_PER_BYTE);
        let mut blocks = Vec::new();
        reader.run(0..tokens.len(), &mut blocks)?;
        reader.finish_blocks(&mut blocks)?;
        Ok(Document {
            api_version: vec![1, 23, 1, 2],
            metadata: reader.metadata,
            blocks,
            media: reader.media,
            media_references: reader.media_references,
            ..Document::empty()
        })
    }
}

fn decode_source<'a>(source: &'a [u8], context: &mut ConversionContext) -> Cow<'a, str> {
    match std::str::from_utf8(source) {
        Ok(text) => Cow::Borrowed(text.strip_prefix('\u{feff}').unwrap_or(text)),
        Err(_) => {
            context.warn(
                DiagnosticCode::InvalidResourceUri,
                "input is not UTF-8 encoded: falling back to latin1",
                None,
            );
            Cow::Owned(source.iter().map(|&byte| char::from(byte)).collect())
        }
    }
}

/// The formatting in force at a point in the text; a group restores it.
#[derive(Clone, Debug, PartialEq)]
struct Properties {
    bold: bool,
    italic: bool,
    strikeout: bool,
    subscript: bool,
    superscript: bool,
    small_caps: bool,
    underline: bool,
    capitals: bool,
    hidden: bool,
    monospace: bool,
    link: Option<Rc<str>>,
    anchor: Option<Rc<str>>,
    outline_level: Option<i64>,
    list: Option<i64>,
    list_level: Option<i64>,
    /// How deeply the text is nested in tables; zero is outside any table.
    table_level: usize,
    /// How many fallback characters follow each `\u` escape.
    fallback_length: usize,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            strikeout: false,
            subscript: false,
            superscript: false,
            small_caps: false,
            underline: false,
            capitals: false,
            hidden: false,
            monospace: false,
            link: None,
            anchor: None,
            outline_level: None,
            list: None,
            list_level: None,
            table_level: 0,
            fallback_length: 1,
        }
    }
}

impl Properties {
    fn is_only_monospace(&self) -> bool {
        self.monospace
            && *self
                == Self {
                    monospace: true,
                    ..Self::default()
                }
    }
}

#[derive(Clone, Debug)]
struct Segment {
    properties: Properties,
    content: Content,
}

#[derive(Clone, Debug)]
enum Content {
    Text(Rc<str>),
    Image(Rc<(Attr, Target)>),
    /// A note and the number of tokens it was built from.
    Note(Rc<Vec<Block>>, usize),
}

impl Content {
    fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Image(_) => "image",
            Self::Note(..) => "*",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ListLevel {
    start: i64,
    style: Option<ListNumberStyle>,
}

struct OpenList {
    number: i64,
    level: i64,
    items: Vec<Vec<Block>>,
}

struct Interpreter<'t, 's, 'c> {
    tokens: &'t [Token<'s>],
    context: &'c mut ConversionContext,
    metadata: BTreeMap<String, MetaValue>,
    media: MediaStore,
    media_references: Vec<MediaReference>,
    properties: Properties,
    pending: Vec<Segment>,
    tables: TableStack,
    lists: Vec<OpenList>,
    /// A list label has been seen, so the next paragraph starts a new item.
    starts_item: bool,
    monospace_fonts: HashMap<i64, bool>,
    styles: HashMap<i64, Range<usize>>,
    list_definitions: HashMap<i64, Rc<Vec<ListLevel>>>,
    list_overrides: HashMap<i64, Rc<Vec<ListLevel>>>,
    charset: Charset,
    fallback_remaining: usize,
    high_surrogate: Option<u16>,
    style_depth: usize,
    work: usize,
    work_limit: usize,
}

impl<'t, 's, 'c> Interpreter<'t, 's, 'c> {
    fn new(tokens: &'t [Token<'s>], context: &'c mut ConversionContext) -> Self {
        Self {
            tokens,
            context,
            metadata: BTreeMap::new(),
            media: MediaStore::default(),
            media_references: Vec::new(),
            properties: Properties::default(),
            pending: Vec::new(),
            tables: TableStack::default(),
            lists: Vec::new(),
            starts_item: false,
            monospace_fonts: HashMap::new(),
            styles: HashMap::new(),
            list_definitions: HashMap::new(),
            list_overrides: HashMap::new(),
            charset: Charset::default(),
            fallback_remaining: 0,
            high_surrogate: None,
            style_depth: 0,
            work: 0,
            work_limit: BASE_WORK,
        }
    }

    fn charge(&mut self, amount: usize) -> Result<(), FormatError> {
        self.work = self.work.saturating_add(amount);
        if self.work > self.work_limit {
            return Err(FormatError::new(
                FORMAT,
                "document expands beyond the processing limit",
            ));
        }
        Ok(())
    }

    fn run(&mut self, range: Range<usize>, blocks: &mut Vec<Block>) -> Result<(), FormatError> {
        let tokens = self.tokens;
        let mut index = range.start;
        while index < range.end {
            self.charge(1)?;
            let token = &tokens[index];
            index += 1;
            match token {
                Token::Text(text) => {
                    self.text(text);
                    continue;
                }
                Token::Byte(byte) => {
                    if self.fallback_remaining > 0 {
                        self.fallback_remaining -= 1;
                        // A skipped escape still shows as an empty link in linked text.
                        self.push_text(String::new());
                    } else {
                        self.high_surrogate = None;
                        self.push_text(self.charset.decode(*byte).to_string());
                    }
                    continue;
                }
                _ => self.fallback_remaining = 0,
            }
            match token {
                Token::Group { end } => {
                    let saved = self.properties.clone();
                    self.group(index..*end, blocks)?;
                    // A bookmark's extent is independent of the groups around it.
                    let anchor_change = self.bookmark_change(index..*end);
                    self.properties = saved;
                    if let Some(anchor) = anchor_change {
                        self.properties.anchor = anchor;
                    }
                    index = *end;
                }
                Token::Symbol(symbol) => self.symbol(*symbol),
                Token::Word(word, parameter) => self.word(word, *parameter, blocks)?,
                Token::Text(_) | Token::Byte(_) | Token::Binary(_) => {}
            }
        }
        Ok(())
    }

    fn text(&mut self, text: &Rc<str>) {
        if self.fallback_remaining == 0 {
            self.high_surrogate = None;
            self.push(Content::Text(Rc::clone(text)));
            return;
        }
        let mut characters = text.chars();
        while self.fallback_remaining > 0 && characters.next().is_some() {
            self.fallback_remaining -= 1;
        }
        if !characters.as_str().is_empty() {
            self.high_surrogate = None;
            self.push_text(characters.as_str().to_owned());
        }
    }

    fn push(&mut self, content: Content) {
        if self.style_depth > 0 {
            self.work = self.work.saturating_add(STYLE_TEXT_WORK);
        }
        self.pending.push(Segment {
            properties: self.properties.clone(),
            content,
        });
    }

    fn push_text(&mut self, text: String) {
        self.push(Content::Text(text.into()));
    }

    fn symbol(&mut self, symbol: char) {
        let text = match symbol {
            '\\' | '{' | '}' => symbol,
            '~' => '\u{a0}',
            '-' => '\u{ad}',
            '_' => '\u{2011}',
            '\n' | '\r' => '\n',
            _ => return,
        };
        self.push_text(text.to_string());
    }

    fn unicode(&mut self, value: i64) {
        let unit = value as u16;
        self.fallback_remaining = self.properties.fallback_length;
        match unit {
            0xd800..=0xdbff => self.high_surrogate = Some(unit),
            0xdc00..=0xdfff => {
                if let Some(high) = self.high_surrogate.take() {
                    self.push_text(String::from_utf16_lossy(&[high, unit]));
                }
            }
            _ => {
                self.high_surrogate = None;
                self.push_text(String::from_utf16_lossy(&[unit]));
            }
        }
    }

    fn word(
        &mut self,
        word: &str,
        parameter: Option<i64>,
        blocks: &mut Vec<Block>,
    ) -> Result<(), FormatError> {
        let enabled = parameter != Some(0);
        match word {
            "par" => self.end_paragraph(blocks)?,
            "pard" => {
                self.end_paragraph(blocks)?;
                self.properties = Properties::default();
                self.apply_style(0, blocks)?;
            }
            "plain" => {
                self.properties = Properties {
                    link: self.properties.link.take(),
                    anchor: self.properties.anchor.take(),
                    outline_level: self.properties.outline_level,
                    list: self.properties.list,
                    list_level: self.properties.list_level,
                    table_level: self.properties.table_level,
                    fallback_length: self.properties.fallback_length,
                    ..Properties::default()
                };
            }
            "s" | "cs" | "ds" | "sbasedon" => {
                self.apply_style(parameter.unwrap_or(0), blocks)?;
            }
            "b" => self.properties.bold = enabled,
            "i" => self.properties.italic = enabled,
            "strike" | "striked" | "deleted" => self.properties.strikeout = enabled,
            "sub" => self.properties.subscript = enabled,
            "super" | "up" => self.properties.superscript = enabled,
            "nosupersub" => {
                self.properties.subscript = false;
                self.properties.superscript = false;
            }
            "scaps" => self.properties.small_caps = enabled,
            "caps" => self.properties.capitals = enabled,
            "v" => self.properties.hidden = enabled,
            "ul" | "uld" | "uldash" | "uldashd" | "uldashdd" | "uldb" | "ulth" | "ulthd"
            | "ulthdash" | "ulw" | "ulwave" => self.properties.underline = enabled,
            "ulnone" => self.properties.underline = false,
            "f" => {
                self.properties.monospace = parameter
                    .and_then(|font| self.monospace_fonts.get(&font))
                    .copied()
                    .unwrap_or(false);
            }
            "outlinelevel" => self.properties.outline_level = parameter,
            "ls" => self.properties.list = parameter,
            "ilvl" => self.properties.list_level = parameter,
            "intbl" => {
                let mut closed = self.close_lists(0);
                closed.append(blocks);
                *blocks = closed;
                self.end_paragraph(blocks)?;
                self.properties.table_level = self.properties.table_level.max(1);
            }
            "itap" => {
                self.end_paragraph(blocks)?;
                let level = usize::try_from(parameter.unwrap_or(1)).unwrap_or(0);
                self.tables.nest(level)?;
                self.properties.table_level = level;
            }
            "trowd" | "row" => self.tables.start_row(self.properties.table_level.max(1))?,
            "nestrow" => self.tables.start_row(self.nested_table_level())?,
            "cell" | "nestcell" => {
                // Text that was not marked as part of a table is dropped here.
                self.end_paragraph(&mut Vec::new())?;
                let level = match word {
                    "cell" => 1,
                    _ => self.nested_table_level(),
                };
                self.tables.end_cell(level)?;
            }
            "uc" => {
                self.properties.fallback_length =
                    usize::try_from(parameter.unwrap_or(1)).unwrap_or(0);
            }
            "u" => {
                if let Some(value) = parameter {
                    self.unicode(value);
                }
            }
            "ansi" => self.charset = Charset::Ansi,
            "mac" => self.charset = Charset::Mac,
            "pc" => self.charset = Charset::Pc,
            "pca" => self.charset = Charset::Pca,
            "ansicpg" => {
                if let Some(page) = parameter.filter(|page| *page != 1252) {
                    self.context.warn(
                        DiagnosticCode::InvalidResourceUri,
                        format!("Unsupported code page {page}. Text will likely be garbled."),
                        None,
                    );
                }
            }
            _ => {
                if let Some(text) = character_word(word) {
                    self.push_text(text.to_owned());
                }
            }
        }
        Ok(())
    }

    /// The table that a nested-table control belongs to.
    fn nested_table_level(&self) -> usize {
        match self.properties.table_level {
            0 => 2,
            level => level,
        }
    }

    fn apply_style(&mut self, number: i64, blocks: &mut Vec<Block>) -> Result<(), FormatError> {
        let Some(range) = self.styles.get(&number).cloned() else {
            return Ok(());
        };
        if self.style_depth >= 32 {
            return Err(FormatError::new(FORMAT, "style is based on itself"));
        }
        self.style_depth += 1;
        let result = self.run(range, blocks);
        self.style_depth -= 1;
        result
    }

    /// The control word that names a group's destination, whether the group is
    /// marked as optional, and the index of the first token after the name.
    fn destination(&self, range: &Range<usize>) -> Option<(&'s str, bool, usize)> {
        let mut index = range.start;
        let optional = matches!(self.tokens[range.clone()].first(), Some(Token::Symbol('*')));
        index += usize::from(optional);
        match self.tokens[index..range.end].first() {
            Some(Token::Word(word, _)) => Some((word, optional, index + 1)),
            _ if optional => Some(("", true, index)),
            _ => None,
        }
    }

    fn group(&mut self, range: Range<usize>, blocks: &mut Vec<Block>) -> Result<(), FormatError> {
        let Some((name, optional, body)) = self.destination(&range) else {
            return self.run(range, blocks);
        };
        let contents = body..range.end;
        match name {
            "fonttbl" => self.read_fonts(contents),
            "stylesheet" => self.read_styles(contents),
            "listtable" => self.read_list_definitions(contents),
            "listoverridetable" => self.read_list_overrides(contents),
            "info" => {
                let saved = std::mem::take(&mut self.pending);
                self.run_groups(contents)?;
                self.pending = saved;
                self.tables.close();
            }
            "listtext" | "pntext" => {
                self.end_paragraph(blocks)?;
                self.starts_item = true;
            }
            "bkmkstart" | "bkmkend" => {}
            "pict" if !optional => self.read_picture(contents)?,
            "field" if !optional => self.read_field(contents, blocks)?,
            "footnote" => {
                let note = self.read_note(contents.clone())?;
                // Pandoc writes notes as optional groups but does not read those.
                if !optional {
                    self.push(Content::Note(Rc::new(note), contents.len()));
                }
            }
            "shppict" | "shpinst" if optional => self.run(contents, blocks)?,
            "sp" if !optional && self.is_shape_property(&contents) => {}
            _ if METADATA_DESTINATIONS.contains(&name) => {
                let saved = optional.then(|| self.pending.clone());
                self.charge(saved.as_ref().map_or(0, Vec::len))?;
                self.run(contents, &mut Vec::new())?;
                let segments = std::mem::take(&mut self.pending);
                let inlines = trim_spaces(self.format(segments)?);
                self.metadata
                    .insert(name.to_owned(), MetaValue::Inlines(inlines));
                self.pending = saved.unwrap_or_default();
            }
            _ if IGNORED_DESTINATIONS.contains(&name) => {}
            _ if optional => {
                let contents = range.start + 1..range.end;
                if self.can_end_paragraph(contents.clone()) {
                    let saved = self.pending.clone();
                    self.charge(saved.len())?;
                    self.run(contents, &mut Vec::new())?;
                    self.pending = saved;
                } else {
                    let length = self.pending.len();
                    self.run(contents, &mut Vec::new())?;
                    self.pending.truncate(length);
                }
            }
            _ => self.run(range, blocks)?,
        }
        Ok(())
    }

    /// Whether interpreting a range could use up the pending text.
    fn can_end_paragraph(&self, range: Range<usize>) -> bool {
        self.tokens[range].iter().any(|token| match token {
            Token::Word(word, _) => {
                matches!(
                    *word,
                    "par"
                        | "pard"
                        | "cell"
                        | "nestcell"
                        | "intbl"
                        | "itap"
                        | "s"
                        | "cs"
                        | "ds"
                        | "sbasedon"
                        | "listtext"
                        | "pntext"
                ) || METADATA_DESTINATIONS.contains(word)
            }
            _ => false,
        })
    }

    /// Interpret only the groups in a range, for destinations whose direct
    /// contents are not text.
    fn run_groups(&mut self, range: Range<usize>) -> Result<(), FormatError> {
        let mut index = range.start;
        while index < range.end {
            let next = match self.tokens[index] {
                Token::Group { end } => {
                    self.run(index..end, &mut Vec::new())?;
                    end
                }
                _ => index + 1,
            };
            index = next;
        }
        Ok(())
    }

    fn is_shape_property(&self, range: &Range<usize>) -> bool {
        let groups = self.child_groups(range.clone());
        let names: Vec<_> = groups
            .iter()
            .filter_map(|group| self.destination(group))
            .map(|(name, ..)| name)
            .collect();
        let covered: usize = groups.iter().map(|group| group.len() + 1).sum();
        covered == range.len() && names == ["sn", "sv"]
    }

    fn child_groups(&self, range: Range<usize>) -> Vec<Range<usize>> {
        let mut groups = Vec::new();
        let mut index = range.start;
        while index < range.end {
            match self.tokens[index] {
                Token::Group { end } => {
                    groups.push(index + 1..end);
                    index = end;
                }
                _ => index += 1,
            }
        }
        groups
    }

    /// The bookmark that applies after a group, if the group starts or ends one.
    fn bookmark_change(&self, range: Range<usize>) -> Option<Option<Rc<str>>> {
        let (name, _, body) = self.destination(&range)?;
        match name {
            "bkmkstart" => match self.tokens[body..range.end].first() {
                Some(Token::Text(text)) => Some(Some(text.trim().into())),
                _ => None,
            },
            "bkmkend" => Some(None),
            _ => None,
        }
    }

    fn read_fonts(&mut self, range: Range<usize>) {
        self.monospace_fonts.clear();
        let mut font = None;
        for token in &self.tokens[range] {
            let Token::Word(word, parameter) = token else {
                continue;
            };
            let monospace = match *word {
                "f" => {
                    font = *parameter;
                    continue;
                }
                "fmodern" => true,
                "fnil" | "froman" | "fswiss" | "fscript" | "fdecor" | "ftech" | "fbidi" => false,
                _ => continue,
            };
            if let Some(font) = font {
                self.monospace_fonts.insert(font, monospace);
            }
        }
    }

    fn read_styles(&mut self, range: Range<usize>) {
        self.styles.clear();
        for group in self.child_groups(range) {
            let (number, start) = match self.tokens[group.clone()].first() {
                Some(Token::Word("s" | "cs" | "ds", number)) => {
                    (number.unwrap_or(0), group.start + 1)
                }
                // This includes optional styles, so the last of those is what
                // `\pard` applies.
                _ => (0, group.start),
            };
            // The style's name is its last text.
            let named = matches!(self.tokens[start..group.end].last(), Some(Token::Text(_)));
            self.styles
                .insert(number, start..group.end - usize::from(named));
        }
    }

    /// The parameter of a control word that is directly in a group.
    fn parameter(&self, range: Range<usize>, name: &str) -> Option<i64> {
        let mut index = range.start;
        while index < range.end {
            match self.tokens[index] {
                Token::Group { end } => {
                    index = end;
                    continue;
                }
                Token::Word(word, Some(value)) if word == name => return Some(value),
                _ => {}
            }
            index += 1;
        }
        None
    }

    fn read_list_definitions(&mut self, range: Range<usize>) {
        self.list_definitions.clear();
        for list in self.child_groups(range) {
            if !matches!(self.destination(&list), Some(("list", false, _))) {
                continue;
            }
            let Some(id) = self.parameter(list.clone(), "listid") else {
                continue;
            };
            let levels = self
                .child_groups(list)
                .into_iter()
                .filter(|group| matches!(self.destination(group), Some(("listlevel", false, _))))
                .map(|level| ListLevel {
                    start: self.parameter(level.clone(), "levelstartat").unwrap_or(1),
                    style: self.parameter(level, "levelnfc").and_then(number_style),
                })
                .collect();
            self.list_definitions.insert(id, Rc::new(levels));
        }
    }

    fn read_list_overrides(&mut self, range: Range<usize>) {
        self.list_overrides.clear();
        for group in self.child_groups(range) {
            let number = self.parameter(group.clone(), "ls");
            let definition = self
                .parameter(group, "listid")
                .and_then(|id| self.list_definitions.get(&id));
            if let (Some(number), Some(definition)) = (number, definition) {
                self.list_overrides.insert(number, Rc::clone(definition));
            }
        }
    }

    fn read_note(&mut self, range: Range<usize>) -> Result<Vec<Block>, FormatError> {
        let pending = std::mem::take(&mut self.pending);
        let lists = std::mem::take(&mut self.lists);
        let properties = self.properties.clone();
        let mut blocks = Vec::new();
        self.run(range, &mut blocks)?;
        self.finish_blocks(&mut blocks)?;
        self.pending = pending;
        self.lists = lists;
        self.properties = properties;
        Ok(blocks)
    }

    fn read_field(
        &mut self,
        range: Range<usize>,
        blocks: &mut Vec<Block>,
    ) -> Result<(), FormatError> {
        let tokens = self.tokens;
        let flags = tokens[range.clone()]
            .iter()
            .take_while(|token| matches!(token, Token::Word(..)))
            .count();
        let start = range.start + flags;
        let Some(Token::Group { end }) = tokens[start..range.end].first() else {
            return Ok(());
        };
        let instruction = start + 1..*end;
        let Some(Token::Group { end: result_end }) = tokens[*end..range.end].first() else {
            return Ok(());
        };
        let result = *end + 1..*result_end;
        if *result_end != range.end {
            return Ok(());
        }
        let (Some(("fldinst", true, instruction_body)), Some(("fldrslt", false, result_body))) =
            (self.destination(&instruction), self.destination(&result))
        else {
            return Ok(());
        };
        let instruction = instruction_body..instruction.end;
        match tokens[instruction.clone()].first() {
            Some(Token::Text(_) | Token::Group { .. }) => {}
            _ => return Ok(()),
        }
        if let Some(target) = self.hyperlink_target(instruction) {
            self.properties.link = Some(target);
        }
        self.run(result_body..result.end, blocks)
    }

    fn hyperlink_target(&self, instruction: Range<usize>) -> Option<Rc<str>> {
        let instruction = match self.tokens[instruction.start] {
            Token::Group { end } => instruction.start + 1..end,
            _ => instruction,
        };
        let mut tokens = self.tokens[instruction]
            .iter()
            // Word puts a blank before the formatting of the instruction.
            .skip_while(|token| match token {
                Token::Word(..) => true,
                Token::Text(text) => text.trim().is_empty(),
                _ => false,
            });
        let Some(Token::Text(text)) = tokens.next() else {
            return None;
        };
        let target = unquote(text.trim().strip_prefix("HYPERLINK")?);
        if !target.is_empty() {
            return Some(target.into());
        }
        if let (Some(Token::Symbol('\\')), Some(Token::Text(switch))) =
            (tokens.next(), tokens.next())
        {
            if let Some(bookmark) = switch.strip_prefix('l') {
                return Some(format!("#{}", unquote(bookmark)).into());
            }
        }
        Some("".into())
    }

    fn read_picture(&mut self, range: Range<usize>) -> Result<(), FormatError> {
        let mut kind = None;
        let mut width = None;
        let mut height = None;
        let mut bytes = Vec::new();
        let mut index = range.start;
        while index < range.end {
            let token = &self.tokens[index];
            index += 1;
            match token {
                Token::Group { end } => index = *end,
                Token::Word("pngblip", _) => kind = Some(("png", "image/png")),
                Token::Word("jpegblip", _) => kind = Some(("jpg", "image/jpeg")),
                Token::Word("emfblip", _) => kind = Some(("emf", "image/emf")),
                Token::Word("picwgoal", value) => width = *value,
                Token::Word("pichgoal", value) => height = *value,
                Token::Binary(data) => bytes = data.to_vec(),
                Token::Text(text) => {
                    self.work = self.work.saturating_add(text.len() / 64);
                    bytes = hexadecimal(text);
                }
                _ => {}
            }
        }
        let Some((extension, media_type)) = kind else {
            return Ok(());
        };
        let digest: String = Sha1::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let name = format!("{digest}.{extension}");
        if !self
            .media_references
            .iter()
            .any(|reference| reference.logical_path == name)
        {
            let asset = self
                .context
                .register_internal(name.clone(), Some(media_type.to_owned()), bytes)
                .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
            self.media_references.push(MediaReference {
                logical_path: name.clone(),
                digest: asset.digest,
            });
            self.media
                .insert(asset)
                .map_err(|error| FormatError::new(FORMAT, error.to_string()))?;
        }
        let mut attributes = Attr::empty();
        for (key, twips) in [("width", width), ("height", height)] {
            if let Some(twips) = twips {
                attributes
                    .key_values
                    .push((key.to_owned(), format!("{}in", inches(twips))));
            }
        }
        let target = Target {
            url: name,
            title: String::new(),
        };
        self.push(Content::Image(Rc::new((attributes, target))));
        Ok(())
    }

    fn format(&mut self, segments: Vec<Segment>) -> Result<Vec<Inline>, FormatError> {
        let cost = segments
            .iter()
            .map(|segment| {
                let name = |name: &Option<Rc<str>>| name.as_ref().map_or(0, |name| name.len());
                let content = match &segment.content {
                    Content::Text(text) => text.len(),
                    Content::Image(_) => 1,
                    Content::Note(_, weight) => *weight,
                };
                content + name(&segment.properties.link) + name(&segment.properties.anchor)
            })
            .sum();
        self.charge(cost)?;
        Ok(format_segments(segments))
    }

    /// Turn the pending text into a block of the kind its first segment asks for.
    fn end_paragraph(&mut self, blocks: &mut Vec<Block>) -> Result<(), FormatError> {
        let starts_item = std::mem::take(&mut self.starts_item);
        let segments = std::mem::take(&mut self.pending);
        let Some(first) = segments.first() else {
            return Ok(());
        };
        let Properties {
            list,
            list_level,
            outline_level,
            table_level,
            ..
        } = first.properties;
        let blank = segments
            .iter()
            .all(|segment| segment.content.text().chars().all(is_space));
        let code = segments.iter().all(|segment| {
            segment.properties.is_only_monospace() && matches!(segment.content, Content::Text(_))
        });

        if let Some(number) = list {
            let paragraph = Block::Para(ends_paragraph(self.format(segments)?));
            if table_level == 0 {
                blocks.extend(self.tables.close());
            }
            let closed =
                self.add_to_list(number, list_level.unwrap_or(0), starts_item, paragraph)?;
            return self.place(table_level, closed, blocks);
        }
        let mut output = Vec::new();
        if table_level == 0 {
            output.extend(self.tables.close());
        }
        output.extend(self.close_lists(0));
        if let Some(level) = outline_level {
            let inlines = trim_spaces(self.format(without_common_emphasis(segments))?);
            output.push(Block::Header(
                level.saturating_add(1),
                Attr::empty(),
                inlines,
            ));
        } else if code {
            let text: String = segments
                .iter()
                .map(|segment| segment.content.text())
                .collect();
            self.charge(text.len())?;
            output.push(Block::CodeBlock(Attr::empty(), text));
        } else if !blank {
            output.push(Block::Para(ends_paragraph(self.format(segments)?)));
        }
        self.place(table_level, output, blocks)
    }

    /// Put finished blocks where text at a table level belongs.
    fn place(
        &mut self,
        table_level: usize,
        mut output: Vec<Block>,
        blocks: &mut Vec<Block>,
    ) -> Result<(), FormatError> {
        if table_level == 0 {
            blocks.append(&mut output);
            Ok(())
        } else {
            self.tables.add_blocks(table_level, output)
        }
    }

    /// Add a paragraph to the innermost list, or to a new one. The lists that end
    /// because of it are returned.
    fn add_to_list(
        &mut self,
        number: i64,
        level: i64,
        starts_item: bool,
        paragraph: Block,
    ) -> Result<Vec<Block>, FormatError> {
        if let Some(open) = self.lists.last_mut() {
            if open.number == number && open.level == level {
                match open.items.last_mut() {
                    Some(item) if !starts_item => item.push(paragraph),
                    _ => open.items.push(vec![paragraph]),
                }
                return Ok(Vec::new());
            }
        }
        let closed = self.close_lists(level);
        if self.lists.len() >= MAX_LIST_DEPTH {
            return Err(FormatError::new(
                FORMAT,
                format!("list nesting exceeds the limit of {MAX_LIST_DEPTH}"),
            ));
        }
        self.lists.push(OpenList {
            number,
            level,
            items: vec![vec![paragraph]],
        });
        Ok(closed)
    }

    /// Close the lists at `level` and deeper. Each goes into the last item of the
    /// list around it; the outermost of them is returned if nothing is around it.
    fn close_lists(&mut self, level: i64) -> Vec<Block> {
        let mut closed = Vec::new();
        while self.lists.last().is_some_and(|list| list.level >= level) {
            let Some(list) = self.lists.pop() else {
                break;
            };
            let definition = self
                .list_overrides
                .get(&list.number)
                .and_then(|levels| levels.get(usize::try_from(list.level).ok()?));
            let block = match definition {
                Some(ListLevel {
                    start,
                    style: Some(style),
                }) => Block::OrderedList(
                    ListAttributes {
                        start: *start,
                        style: *style,
                        delimiter: ListNumberDelimiter::Period,
                    },
                    list.items,
                ),
                _ => Block::BulletList(list.items),
            };
            match self
                .lists
                .last_mut()
                .and_then(|outer| outer.items.last_mut())
            {
                Some(item) => item.push(block),
                None => closed.push(block),
            }
        }
        closed
    }

    fn finish_blocks(&mut self, blocks: &mut Vec<Block>) -> Result<(), FormatError> {
        self.end_paragraph(blocks)?;
        blocks.extend(self.tables.close());
        blocks.extend(self.close_lists(0));
        Ok(())
    }
}

fn number_style(format: i64) -> Option<ListNumberStyle> {
    match format {
        0 => Some(ListNumberStyle::Decimal),
        1 => Some(ListNumberStyle::UpperRoman),
        2 => Some(ListNumberStyle::LowerRoman),
        3 => Some(ListNumberStyle::UpperAlpha),
        4 => Some(ListNumberStyle::LowerAlpha),
        23 | 255 => None,
        _ => Some(ListNumberStyle::DefaultStyle),
    }
}

fn character_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "line" => "\n",
        "tab" => "\t",
        "bullet" => "\u{2022}",
        "emdash" => "\u{2014}",
        "endash" => "\u{2013}",
        "lquote" => "\u{2018}",
        "rquote" => "\u{2019}",
        "ldblquote" => "\u{201c}",
        "rdblquote" => "\u{201d}",
        "enspace" => "\u{2002}",
        "emspace" => "\u{2003}",
        _ => return None,
    })
}

fn unquote(text: &str) -> &str {
    text.trim().trim_matches('"')
}

/// Decode pairs of digits. A pair counts for as much of it as is hexadecimal.
fn hexadecimal(text: &str) -> Vec<u8> {
    let digit = |byte: u8| char::from(byte).to_digit(16).map(|digit| digit as u8);
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            pair.iter()
                .map_while(|&byte| digit(byte))
                .fold(0, |value, digit| (value << 4) | digit)
        })
        .collect()
}

/// Whether Pandoc counts a character as white space when it looks for blank text.
fn is_space(character: char) -> bool {
    character.is_whitespace() && !matches!(character, '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// A length in inches, in the notation that Pandoc prints.
fn inches(twips: i64) -> String {
    let value = twips as f64 / 1440.0;
    if value == 0.0 || (0.1..1e7).contains(&value.abs()) {
        return format!("{value:?}");
    }
    let scientific = format!("{value:e}");
    match scientific.split_once('e') {
        Some((digits, exponent)) if !digits.contains('.') => format!("{digits}.0e{exponent}"),
        _ => scientific,
    }
}
