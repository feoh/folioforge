//! Blocks from a tag stream.
//!
//! HTML leaves many end tags out and browsers accept misplaced ones. An
//! element is read only if its end can be found by the rules in [`super::elements`];
//! otherwise its start tag is ignored and its content read in place.

use super::super::attributes::is_html5_attribute;
use super::super::tags::{Open, Tag, tokenize};
use super::builder::{Inlines, is_space};
use super::elements::ends_element;
use crate::registry::FormatOptions;
use base64::Engine as _;
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_DEPTH: usize = 512;
/// Every reference to a note repeats its text, so the total is limited.
const MAX_NOTE_BYTES: usize = 8 * 1024 * 1024;

/// Where inline content stands, which decides what may interrupt it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(super) struct Position {
    /// Loose text rather than the content of a paragraph or heading.
    pub loose: bool,
    pub in_list: bool,
    pub in_code: bool,
    pub preformatted: bool,
}

pub(super) struct Parser<'a> {
    pub tags: &'a [Tag],
    pub index: usize,
    end: usize,
    depth: usize,
    pub options: &'a FormatOptions,
    pub position: Position,
    pub code: Attr,
    pub in_single_quote: bool,
    pub in_note: bool,
    note_bytes: usize,
    /// Content of end notes by identifier.
    pub notes: &'a HashMap<String, Range<usize>>,
    pub base: Option<String>,
    /// Elements that turned out to have no end where they stand.
    unended: HashSet<(usize, Position)>,
    pub error: Option<String>,
}

/// The content range of every identified list item in an end-note section.
pub(super) fn note_ranges(tags: &[Tag]) -> HashMap<String, Range<usize>> {
    let mut notes = HashMap::new();
    let mut index = 0;
    while index < tags.len() {
        let Tag::Open(open) = &tags[index] else {
            index += 1;
            continue;
        };
        if !open.has_role("doc-endnotes") {
            index += 1;
            continue;
        }
        let end = matching_end(tags, index);
        let mut inner = index + 1;
        while inner < end {
            match &tags[inner] {
                Tag::Open(item) if item.name == "li" && item.attribute("id").is_some() => {
                    let item_end = matching_end(tags, inner).min(end);
                    let id = item.attribute("id").unwrap_or_default().to_owned();
                    notes.entry(id).or_insert(inner + 1..item_end);
                    inner = item_end.max(inner + 1);
                }
                _ => inner += 1,
            }
        }
        index = end.max(index + 1);
    }
    notes
}

/// Index of the end tag for the start tag at `start`, or the end of input.
pub(super) fn matching_end(tags: &[Tag], start: usize) -> usize {
    let Some(Tag::Open(open)) = tags.get(start) else {
        return start;
    };
    let mut nesting = 0_usize;
    for (index, tag) in tags.iter().enumerate().skip(start) {
        match tag {
            Tag::Open(other) if other.name == open.name => nesting += 1,
            Tag::Close(name) if *name == open.name => {
                nesting -= 1;
                if nesting == 0 {
                    return index;
                }
            }
            _ => {}
        }
    }
    tags.len()
}

impl<'a> Parser<'a> {
    pub fn new(
        tags: &'a [Tag],
        notes: &'a HashMap<String, Range<usize>>,
        options: &'a FormatOptions,
    ) -> Self {
        Self {
            tags,
            index: 0,
            end: tags.len(),
            depth: 0,
            options,
            position: Position::default(),
            code: Attr::empty(),
            in_single_quote: false,
            in_note: false,
            note_bytes: 0,
            notes,
            base: None,
            unended: HashSet::new(),
            error: None,
        }
    }

    pub fn peek(&self) -> Option<&'a Tag> {
        (self.index < self.end)
            .then(|| self.tags.get(self.index))
            .flatten()
    }

    pub fn has_extension(&self, name: &str) -> bool {
        self.options
            .extensions
            .iter()
            .rev()
            .find(|extension| extension.name == name)
            .map_or_else(
                || {
                    matches!(
                        name,
                        "auto_identifiers" | "line_blocks" | "native_divs" | "native_spans"
                    )
                },
                |extension| extension.enabled,
            )
    }

    /// Read an element whose start tag is next. When `read` finds no end for
    /// it, everything is as before and the element is not tried again here.
    pub fn attempt<T>(&mut self, read: impl FnOnce(&mut Self, &'a Open) -> Option<T>) -> Option<T> {
        let Some(Tag::Open(open)) = self.peek() else {
            return None;
        };
        let start = self.index;
        if self.error.is_some() || self.unended.contains(&(start, self.position)) {
            return None;
        }
        if self.depth >= MAX_DEPTH {
            self.error = Some(format!(
                "HTML tree exceeds the maximum nesting depth of {MAX_DEPTH}"
            ));
            return None;
        }
        self.index += 1;
        self.depth += 1;
        let position = self.position;
        let result = read(self, open);
        self.depth -= 1;
        self.position = position;
        if result.is_none() {
            self.index = start;
            self.unended.insert((start, position));
        }
        result
    }

    /// Whether `element` ends here. Consumes its own end tag.
    pub fn at_end_of(&mut self, element: &str) -> Option<bool> {
        match self.peek() {
            None => Some(true),
            Some(Tag::Close(name)) if name == element => {
                self.index += 1;
                Some(true)
            }
            Some(tag) if ends_element(tag, element) => Some(true),
            _ => None,
        }
    }

    pub fn blocks_until_end_of(&mut self, element: &str) -> Vec<Block> {
        let mut blocks = Vec::new();
        while self.error.is_none() && self.at_end_of(element).is_none() {
            self.block(&mut blocks);
        }
        blocks
    }

    pub fn document_blocks(&mut self) -> Vec<Block> {
        let mut blocks = Vec::new();
        while self.error.is_none() && self.peek().is_some() {
            self.block(&mut blocks);
        }
        promote_plain(&mut blocks, false);
        blocks
    }

    /// Blocks of an end note.
    pub fn note(&mut self, id: &str) -> Vec<Block> {
        let Some(range) = self.notes.get(id) else {
            return Vec::new();
        };
        self.note_bytes += self.tags[range.clone()]
            .iter()
            .map(|tag| match tag {
                Tag::Text(text) => text.len() + 1,
                _ => 1,
            })
            .sum::<usize>();
        if self.note_bytes > MAX_NOTE_BYTES {
            self.error = Some(format!(
                "repeated notes exceed the {MAX_NOTE_BYTES} byte limit"
            ));
            return Vec::new();
        }
        let outer = (self.index, self.end, self.position);
        (self.index, self.end) = (range.start, range.end);
        self.position = Position::default();
        self.in_note = true;
        let mut blocks = Vec::new();
        while self.error.is_none() && self.peek().is_some() {
            self.block(&mut blocks);
        }
        promote_plain(&mut blocks, true);
        self.in_note = false;
        (self.index, self.end, self.position) = outer;
        blocks
    }

    /// Read one block, or skip one tag.
    fn block(&mut self, out: &mut Vec<Block>) {
        let position = self.position;
        self.position = Position {
            in_list: position.in_list,
            ..Position::default()
        };
        self.block_here(out);
        self.position = position;
    }

    fn block_here(&mut self, out: &mut Vec<Block>) {
        match self.peek() {
            Some(Tag::Text(text)) if text.chars().all(is_space) => self.index += 1,
            Some(Tag::Open(open)) => {
                if let Some(blocks) = self.element(open) {
                    out.extend(blocks);
                } else {
                    self.loose_text(out);
                }
            }
            Some(_) => self.loose_text(out),
            None => {}
        }
    }

    fn element(&mut self, open: &'a Open) -> Option<Vec<Block>> {
        let name = open.name.as_str();
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.attempt(|parser, open| {
                let level = i64::from(open.name.as_bytes()[1] - b'0');
                let inlines = parser.inlines_until_end_of(&open.name)?;
                Some(vec![Block::Header(
                    level,
                    attributes(open, &[]),
                    inlines.trimmed(),
                )])
            }),
            "p" => self.attempt(|parser, _| {
                let inlines = parser.inlines_until_end_of("p")?.trimmed();
                if inlines.is_empty() && !parser.has_extension("empty_paragraphs") {
                    return Some(Vec::new());
                }
                Some(vec![Block::Para(inlines)])
            }),
            "ul" => {
                self.attempt(|parser, _| Some(vec![Block::BulletList(parser.list_items("ul")?)]))
            }
            "ol" => self.attempt(|parser, open| {
                let items = parser.list_items("ol")?;
                Some(vec![Block::OrderedList(list_attributes(open), items)])
            }),
            "dl" => self.attempt(|parser, _| parser.definition_list()),
            "blockquote" => self.attempt(|parser, _| {
                parser.position.in_list = false;
                let mut blocks = parser.blocks_until_end_of("blockquote");
                promote_plain(&mut blocks, false);
                Some(vec![Block::BlockQuote(blocks)])
            }),
            "pre" => self.attempt(|parser, open| {
                parser
                    .code_block(open)
                    .map_or_else(|| parser.preformatted(), |block| Some(vec![block]))
            }),
            "hr" => {
                self.index += 1;
                Some(vec![Block::HorizontalRule])
            }
            "table" => self.attempt(|parser, open| Some(parser.table(open)?.into_iter().collect())),
            "figure" => self.attempt(|parser, open| Some(vec![parser.figure(open)])),
            "iframe" => self.attempt(|parser, open| parser.data_frame(open)),
            "div" | "section" | "header" | "aside" | "main" => {
                self.attempt(|parser, open| parser.container(open))
            }
            _ if open.has_role("doc-endnotes") => {
                self.attempt(|parser, open| parser.container(open))
            }
            "head" => {
                self.index = matching_end(self.tags, self.index).min(self.end);
                Some(Vec::new())
            }
            "script" if super::inlines::script_math(open).is_some() => None,
            "script" | "style" | "textarea" => {
                let end = (matching_end(self.tags, self.index) + 1).min(self.end);
                let source = self.index..end;
                self.index = end;
                if self.has_extension("raw_html") {
                    let html = super::super::tags::render(&self.tags[source]);
                    return Some(vec![Block::RawBlock("html".into(), html)]);
                }
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// Text outside any paragraph. Tags that start nothing are skipped.
    fn loose_text(&mut self, out: &mut Vec<Block>) {
        let start = self.index;
        self.position.loose = true;
        let mut inlines = Inlines::default();
        while self.error.is_none() && self.inline(&mut inlines) {}
        if self.index == start {
            if self.has_extension("raw_html")
                && let Some(tag) = self.peek()
            {
                out.push(Block::RawBlock(
                    "html".into(),
                    super::super::tags::render(std::slice::from_ref(tag)),
                ));
            }
            self.index += 1;
        }
        let inlines = inlines.trimmed();
        if !inlines.is_empty() {
            out.push(Block::Plain(inlines));
        }
    }

    fn list_items(&mut self, list: &str) -> Option<Vec<Vec<Block>>> {
        let mut items: Vec<Vec<Block>> = Vec::new();
        self.position.in_list = true;
        loop {
            match self.peek() {
                _ if self.error.is_some() => return None,
                None => return None,
                Some(Tag::Close(name)) if name == list => {
                    self.index += 1;
                    break;
                }
                Some(Tag::Close(name)) if matches!(name.as_str(), "ul" | "ol") => return None,
                Some(Tag::Open(open)) if open.name == "li" => {
                    self.index += 1;
                    let blocks = self.blocks_until_end_of("li");
                    items.push(identified_item(open, blocks));
                }
                _ => {
                    let mut stray = Vec::new();
                    self.block(&mut stray);
                    if stray.is_empty() {
                        continue;
                    }
                    match items.last_mut() {
                        Some(item) => item.extend(stray),
                        None => items.push(stray),
                    }
                }
            }
        }
        for item in &mut items {
            promote_plain(item, true);
        }
        Some(items)
    }

    fn definition_list(&mut self) -> Option<Vec<Block>> {
        let mut items = Vec::new();
        self.position.in_list = true;
        loop {
            match self.next_definition_part()? {
                None => {
                    self.index += 1;
                    break;
                }
                Some("dt") => {}
                Some(_) => return None,
            }
            let mut term = Inlines::default();
            while self.next_definition_part()? == Some("dt") {
                self.index += 1;
                let part = self.inlines_until_end_of("dt")?.trimmed();
                if !term.is_empty() {
                    term.push(Inline::LineBreak);
                }
                term.append(part);
            }
            let mut definitions = Vec::new();
            while self.next_definition_part()? == Some("dd") {
                self.index += 1;
                let mut blocks = self.blocks_until_end_of("dd");
                promote_plain(&mut blocks, true);
                definitions.push(blocks);
            }
            if definitions.is_empty() {
                return None;
            }
            items.push((term.into_vec(), definitions));
        }
        Some(vec![Block::DefinitionList(items)])
    }

    /// Skip to the next `dt` or `dd`, or to the end of the list.
    fn next_definition_part(&mut self) -> Option<Option<&'static str>> {
        loop {
            match self.peek()? {
                Tag::Open(open) if open.name == "dt" => return Some(Some("dt")),
                Tag::Open(open) if open.name == "dd" => return Some(Some("dd")),
                Tag::Close(name) if name == "dl" => return Some(None),
                _ => self.index += 1,
            }
        }
    }

    fn figure(&mut self, open: &Open) -> Block {
        let mut content = Vec::new();
        let mut caption = Vec::new();
        self.position.in_list = false;
        while self.error.is_none() && self.at_end_of("figure").is_none() {
            if matches!(self.peek(), Some(Tag::Open(open)) if open.name == "figcaption") {
                self.index += 1;
                caption.extend(self.blocks_until_end_of("figcaption"));
            } else {
                self.block(&mut content);
            }
        }
        Block::Figure(
            attributes(open, &[]),
            Caption {
                short: None,
                long: caption,
            },
            content,
        )
    }

    /// A frame whose document is part of its address. Others are not loaded.
    fn data_frame(&mut self, open: &Open) -> Option<Vec<Block>> {
        let data = open.attribute("src")?.strip_prefix("data:")?;
        let (kind, content) = data.split_once(',')?;
        let bytes = if kind.ends_with(";base64") {
            base64::engine::general_purpose::STANDARD
                .decode(content.trim())
                .ok()?
        } else {
            percent_decode(content)
        };
        self.index = (matching_end(self.tags, self.index - 1) + 1).min(self.end);
        let source = String::from_utf8_lossy(&bytes);
        let tags = tokenize(&source);
        let notes = note_ranges(&tags);
        let mut inner = Parser::new(&tags, &notes, self.options);
        inner.depth = self.depth;
        let blocks = inner.document_blocks();
        self.error = self.error.take().or(inner.error);
        let mut attr = Attr::empty();
        attr.classes.push("iframe".into());
        Some(vec![Block::Div(attr, blocks)])
    }

    fn container(&mut self, open: &Open) -> Option<Vec<Block>> {
        self.position.in_list = false;
        let mut attr = attributes(open, &[]);
        if open.name == "div"
            && self.has_extension("line_blocks")
            && attr.identifier.is_empty()
            && attr.key_values.is_empty()
            && attr.classes == ["line-block"]
        {
            return Some(vec![Block::LineBlock(self.line_block()?)]);
        }
        if !self.has_extension("native_divs") && !open.has_role("doc-endnotes") {
            return None;
        }
        let mut blocks = self.blocks_until_end_of(&open.name);
        if open.has_role("doc-endnotes") {
            blocks.retain(|block| {
                !matches!(
                    block,
                    Block::HorizontalRule | Block::OrderedList(..) | Block::BulletList(_)
                )
            });
            if blocks.is_empty() {
                return Some(blocks);
            }
        }
        match open.name.as_str() {
            "main" if open.attribute("role").is_none() => {
                attr.key_values.push(("role".into(), "main".into()));
            }
            name @ ("section" | "header" | "aside") if !open.has_role("doc-endnotes") => {
                attr.classes.insert(0, name.to_owned())
            }
            _ => {}
        }
        Some(if self.has_extension("native_divs") {
            vec![Block::Div(attr, blocks)]
        } else {
            blocks
        })
    }

    fn line_block(&mut self) -> Option<Vec<Vec<Inline>>> {
        let inlines = self.inlines_until_end_of("div")?;
        let mut lines = vec![Inlines::default()];
        for inline in inlines.into_vec() {
            if matches!(inline, Inline::LineBreak) {
                lines.push(Inlines::default());
            } else if let Some(line) = lines.last_mut() {
                line.push(inline);
            }
        }
        Some(lines.into_iter().map(Inlines::trimmed).collect())
    }

    /// A `pre` element that starts with a `code` element.
    fn code_block(&mut self, open: &Open) -> Option<Block> {
        let mut index = self.index;
        if matches!(self.tags.get(index), Some(Tag::Text(text)) if text == "\n") {
            index += 1;
        }
        let Some(Tag::Open(code)) = self.tags.get(index).filter(|_| index < self.end) else {
            return None;
        };
        if code.name != "code" {
            return None;
        }
        let end = matching_end(self.tags, self.index - 1).min(self.end);
        let mut text = String::new();
        for tag in &self.tags[index..end] {
            match tag {
                Tag::Text(part) => text.push_str(part),
                Tag::Open(open) if open.name == "br" => text.push('\n'),
                _ => {}
            }
        }
        if text.ends_with('\n') {
            text.pop();
        }
        self.index = (end + 1).min(self.end);
        let mut attr = attributes(open, &[]);
        let inner = attributes(code, &[]);
        if attr.identifier.is_empty() {
            attr.identifier = inner.identifier;
        }
        if attr.classes.is_empty() {
            attr.classes = inner.classes;
        }
        attr.key_values.extend(inner.key_values);
        for class in &mut attr.classes {
            if let Some(language) = class.strip_prefix("language-") {
                *class = language.to_owned();
            }
        }
        Some(Block::CodeBlock(attr, text))
    }

    fn preformatted(&mut self) -> Option<Vec<Block>> {
        self.position.preformatted = true;
        let inlines = self.inlines_until_end_of("pre")?;
        if inlines.is_empty() {
            return Some(Vec::new());
        }
        Some(vec![Block::Plain(inlines.into_vec())])
    }
}

/// An item keeps its identifier on its text, or on a Div around its blocks.
fn identified_item(open: &Open, mut blocks: Vec<Block>) -> Vec<Block> {
    let Some(identifier) = open.attribute("id").filter(|id| !id.is_empty()) else {
        return blocks;
    };
    let mut attr = Attr::empty();
    attr.identifier = identifier.to_owned();
    if let [Block::Plain(inlines)] = blocks.as_mut_slice() {
        let content = std::mem::take(inlines);
        inlines.push(Inline::Span(attr, content));
        return blocks;
    }
    vec![Block::Div(attr, blocks)]
}

fn list_attributes(open: &Open) -> ListAttributes {
    let from_name = |name: &str| match name {
        "decimal" => Some(ListNumberStyle::Decimal),
        "lower-roman" => Some(ListNumberStyle::LowerRoman),
        "upper-roman" => Some(ListNumberStyle::UpperRoman),
        "lower-alpha" => Some(ListNumberStyle::LowerAlpha),
        "upper-alpha" => Some(ListNumberStyle::UpperAlpha),
        _ => None,
    };
    let from_type = open.attribute("type").and_then(|kind| match kind {
        "1" => Some(ListNumberStyle::Decimal),
        "a" => Some(ListNumberStyle::LowerAlpha),
        "A" => Some(ListNumberStyle::UpperAlpha),
        "i" => Some(ListNumberStyle::LowerRoman),
        "I" => Some(ListNumberStyle::UpperRoman),
        _ => None,
    });
    let style = from_type
        .or_else(|| {
            open.attribute("style")
                .and_then(|style| style_property(style, "list-style-type"))
                .and_then(from_name)
        })
        .or_else(|| open.attribute("class").and_then(from_name))
        .unwrap_or(ListNumberStyle::DefaultStyle);
    ListAttributes {
        start: open
            .attribute("start")
            .and_then(|start| start.trim().parse().ok())
            .unwrap_or(1),
        style,
        delimiter: ListNumberDelimiter::DefaultDelim,
    }
}

/// The value of one property in an inline style.
pub(super) fn style_property<'s>(style: &'s str, property: &str) -> Option<&'s str> {
    style.split(';').find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        (name.trim() == property).then(|| value.trim())
    })
}

/// Document attributes of an element, without those in `consumed`.
pub(super) fn attributes(open: &Open, consumed: &[&str]) -> Attr {
    let mut attr = Attr::empty();
    let mut epub_types = Vec::new();
    for (name, value) in &open.attributes {
        match name.as_str() {
            name if consumed.contains(&name) => {}
            "id" => attr.identifier.clone_from(value),
            "class" => attr.classes = words(value),
            _ => {
                if name == "epub:type" {
                    epub_types = words(value);
                }
                // The prefix stays where the bare name has another meaning.
                let name = name
                    .strip_prefix("data-")
                    .filter(|bare| !is_html5_attribute(bare))
                    .unwrap_or(name);
                attr.key_values.push((name.to_owned(), value.clone()));
            }
        }
    }
    attr.classes.extend(epub_types);
    attr
}

fn words(value: &str) -> Vec<String> {
    value.split_whitespace().map(str::to_owned).collect()
}

fn percent_decode(source: &str) -> Vec<u8> {
    let bytes = source.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let escaped = bytes
            .get(index + 1..index + 3)
            .filter(|_| byte == b'%')
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        decoded.push(escaped.unwrap_or(byte));
        index += if escaped.is_some() { 3 } else { 1 };
    }
    decoded
}

/// Loose text between paragraph-like blocks is a paragraph too.
fn promote_plain(blocks: &mut [Block], in_list: bool) {
    let among_paragraphs = blocks.iter().any(|block| match block {
        Block::Para(_) | Block::CodeBlock(..) | Block::Header(..) | Block::BlockQuote(_) => true,
        Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_) => !in_list,
        _ => false,
    });
    if !among_paragraphs {
        return;
    }
    for block in blocks {
        if let Block::Plain(inlines) = block {
            *block = Block::Para(std::mem::take(inlines));
        }
    }
}
