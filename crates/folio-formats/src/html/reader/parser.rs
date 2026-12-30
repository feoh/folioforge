//! Blocks from a tag stream.
//!
//! HTML leaves many end tags out and browsers accept misplaced ones. An
//! element is read only if its end can be found by the rules in [`super::elements`];
//! otherwise its start tag is ignored and its content read in place.

use super::super::attributes::is_html5_attribute;
use super::super::tags::{Open, Tag, tokenize};
use super::builder::{Inlines, is_space};
use super::elements::{ends_element, is_block_element};
use crate::extensions::Extensions;
use base64::Engine as _;
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle,
};
use std::collections::{BTreeMap, HashMap, HashSet};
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

/// Something that the document names and does not have.
pub enum Missing {
    Note(String),
    /// The address of a frame, which is no URL.
    Frame(String),
}

pub(super) struct Parser<'a> {
    pub tags: &'a [Tag],
    pub index: usize,
    pub end: usize,
    depth: usize,
    extensions: &'a Extensions,
    pub position: Position,
    pub code: Attr,
    pub in_single_quote: bool,
    pub in_note: bool,
    /// Whether links back to the text are left out.
    pub drops_backlinks: bool,
    note_bytes: usize,
    /// Notes by identifier.
    pub notes: &'a HashMap<String, NoteSource>,
    /// What the document names and does not have, by the index of the tag.
    pub missing: BTreeMap<usize, Missing>,
    /// The tags that are passed over, if they are of interest: the index of
    /// the last one and their text.
    pub skipped: Option<Vec<(usize, String)>>,
    pub base: Option<String>,
    /// Elements that turned out to have no end where they stand.
    unended: HashSet<(usize, Position)>,
    /// [`matching_end`] of every start tag, once it is needed.
    ends: Option<Vec<usize>>,
    pub error: Option<String>,
}

/// Where the content of a note stands.
#[derive(Clone, Debug)]
pub(super) struct NoteSource {
    content: Range<usize>,
    /// Whether it is part of an end-note section, whose links back to the
    /// text are not part of the notes.
    in_endnotes: bool,
}

/// The EPUB vocabulary term an element is marked with.
pub(super) fn epub_type(open: &Open) -> &str {
    open.attribute("type")
        .or_else(|| open.attribute("epub:type"))
        .unwrap_or_default()
}

fn is_endnotes(open: &Open, epub: bool) -> bool {
    open.has_role("doc-endnotes") || (epub && matches!(epub_type(open), "footnotes" | "rearnotes"))
}

fn is_epub_note(open: &Open) -> bool {
    matches!(epub_type(open), "footnote" | "rearnote") && is_block_element(&open.name)
}

/// Whether an element is only read together with the list or table around it.
fn is_part(open: &Open) -> bool {
    matches!(
        open.name.as_str(),
        "li" | "dt" | "dd" | "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "caption"
    )
}

/// Every identified note: list items in end-note sections and, in EPUB
/// chapters, elements marked as notes. The last one with an identifier counts.
pub(super) fn note_sources(tags: &[Tag], epub: bool) -> HashMap<String, NoteSource> {
    let is_single_note = |open: &Open| epub && is_epub_note(open) && !is_part(open);
    let is_note = |open: &Open| is_endnotes(open, epub) || is_single_note(open);
    let mut notes = HashMap::new();
    if !tags
        .iter()
        .any(|tag| matches!(tag, Tag::Open(open) if is_note(open)))
    {
        return notes;
    }
    let ends = element_ends(tags);
    let (mut section_end, mut bullets_end, mut item_end) = (0, 0, 0);
    for (index, tag) in tags.iter().enumerate() {
        let Tag::Open(open) = tag else {
            continue;
        };
        if is_endnotes(open, epub) {
            section_end = section_end.max(ends[index]);
        }
        let in_endnotes = index < section_end;
        let is_item = open.name == "li"
            && in_endnotes
            && index >= bullets_end
            && index >= item_end
            && open.attribute("id").is_some();
        if open.name == "ul" && index >= item_end {
            bullets_end = bullets_end.max(ends[index]);
        }
        if is_item {
            item_end = ends[index];
        } else if !is_single_note(open) {
            continue;
        }
        let id = open.attribute("id").unwrap_or_default().to_owned();
        let end = if is_item {
            ends[index].min(section_end)
        } else {
            ends[index]
        };
        let content = index + 1..end;
        notes.insert(
            id,
            NoteSource {
                content,
                in_endnotes,
            },
        );
    }
    notes
}

/// [`matching_end`] of every start tag.
fn element_ends(tags: &[Tag]) -> Vec<usize> {
    let mut ends = vec![tags.len(); tags.len()];
    let mut unclosed: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, tag) in tags.iter().enumerate() {
        match tag {
            Tag::Open(open) => unclosed.entry(&open.name).or_default().push(index),
            Tag::Close(name) => {
                if let Some(start) = unclosed.get_mut(name.as_str()).and_then(Vec::pop) {
                    ends[start] = index;
                }
            }
            Tag::Text(_) | Tag::Comment(_) | Tag::Declaration(_) => {}
        }
    }
    ends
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
        notes: &'a HashMap<String, NoteSource>,
        extensions: &'a Extensions,
    ) -> Self {
        Self {
            tags,
            index: 0,
            end: tags.len(),
            depth: 0,
            extensions,
            position: Position::default(),
            code: Attr::empty(),
            in_single_quote: false,
            in_note: false,
            drops_backlinks: false,
            note_bytes: 0,
            notes,
            missing: BTreeMap::new(),
            skipped: None,
            base: None,
            unended: HashSet::new(),
            ends: None,
            error: None,
        }
    }

    /// The blocks of one part of the document. Its notes can stand elsewhere.
    pub fn blocks_within(&mut self, part: Range<usize>) -> Vec<Block> {
        (self.index, self.end) = (part.start, part.end);
        self.document_blocks()
    }

    /// The tags up to where this part of the document ends.
    pub fn tags_here(&self) -> &'a [Tag] {
        &self.tags[..self.end]
    }

    pub fn peek(&self) -> Option<&'a Tag> {
        (self.index < self.end)
            .then(|| self.tags.get(self.index))
            .flatten()
    }

    pub fn has_extension(&self, name: &str) -> bool {
        self.extensions.has(name)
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
        let skipped = self.skipped_count();
        let result = read(self, open);
        self.depth -= 1;
        self.position = position;
        if result.is_none() {
            self.index = start;
            self.unended.insert((start, position));
            self.forget_skipped(skipped);
        }
        result
    }

    fn skipped_count(&self) -> usize {
        self.skipped.as_ref().map_or(0, Vec::len)
    }

    /// Drop the notes after the first `count`, since the tags are read again.
    fn forget_skipped(&mut self, count: usize) {
        if let Some(skipped) = &mut self.skipped {
            skipped.truncate(count);
        }
    }

    /// Take note of tags that are passed over, up to the one before `end`.
    pub fn skip_tags(&mut self, tags: Range<usize>) {
        if let Some(skipped) = &mut self.skipped {
            let last = tags.end.saturating_sub(1);
            let markup = super::super::tags::render(&self.tags[tags]);
            skipped.push((last, markup));
        }
    }

    /// Take note of the next tag, which is passed over.
    pub fn skip_tag(&mut self) {
        if let Some(skipped) = &mut self.skipped
            && let Some(tag) = self.tags.get(self.index)
        {
            let parts = super::super::tags::render_separately(tag);
            skipped.extend(parts.into_iter().map(|markup| (self.index, markup)));
        }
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
        blocks.shrink_to_fit();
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

    /// Blocks of an end note, which the tag at `reference` names.
    pub fn note(&mut self, id: &str, reference: usize) -> Vec<Block> {
        let Some(source) = self.notes.get(id) else {
            self.missing.insert(reference, Missing::Note(id.to_owned()));
            return Vec::new();
        };
        let range = source.content.clone();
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
        self.drops_backlinks = source.in_endnotes;
        // What it passes over counts where the note stands.
        let skipped = self.skipped.take();
        let mut blocks = Vec::new();
        while self.error.is_none() && self.peek().is_some() {
            self.block(&mut blocks);
        }
        self.skipped = skipped;
        promote_plain(&mut blocks, true);
        self.in_note = false;
        self.drops_backlinks = false;
        (self.index, self.end, self.position) = outer;
        blocks
    }

    /// Read one block, or skip one tag.
    fn block(&mut self, out: &mut Vec<Block>) {
        let position = self.position;
        self.position = Position {
            in_list: position.in_list,
            preformatted: position.preformatted,
            ..Position::default()
        };
        self.block_here(out);
        self.position = position;
    }

    fn block_here(&mut self, out: &mut Vec<Block>) {
        match self.peek() {
            Some(Tag::Text(text)) if text.chars().all(is_space) && !self.position.preformatted => {
                self.index += 1;
            }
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
        if let Some(blocks) = self.epub_element(open) {
            return Some(blocks);
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.attempt(|parser, open| {
                let level = i64::from(open.name.as_bytes()[1] - b'0');
                let inlines = parser.inlines_until_end_of(&open.name)?;
                Some(vec![Block::Header(
                    level,
                    heading_attributes(open),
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
            "table" => self.attempt(|parser, open| Some(vec![parser.table(open)?])),
            "figure" => self.attempt(|parser, open| Some(vec![parser.figure(open)])),
            "iframe" if !self.has_extension("raw_html") => {
                self.attempt(|parser, open| parser.data_frame(open))
            }
            "div" | "section" | "header" | "aside" | "main" => {
                self.attempt(|parser, open| parser.container(open))
            }
            _ if open.has_role("doc-endnotes") => {
                self.attempt(|parser, open| parser.container(open))
            }
            "head" => {
                self.index = matching_end(self.tags_here(), self.index).min(self.end);
                Some(Vec::new())
            }
            "script" if super::inlines::script_math(open).is_some() => None,
            "script" | "style" | "textarea" => {
                let end = (matching_end(self.tags_here(), self.index) + 1).min(self.end);
                let source = self.index..end;
                self.index = end;
                if self.has_extension("raw_html") {
                    let html = super::super::tags::render(&self.tags[source]);
                    return Some(vec![Block::RawBlock("html".into(), html)]);
                }
                self.skip_tags(source);
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// Elements whose place in a book decides how they are read.
    fn epub_element(&mut self, open: &'a Open) -> Option<Vec<Block>> {
        let kind = epub_type(open);
        let name = open.name.as_str();
        if self.has_extension("epub_html_exts") {
            if name == "switch" {
                return self.attempt(|parser, _| parser.epub_switch());
            }
            if kind.contains("chapter") && matches!(name, "article" | "aside" | "nav" | "section") {
                return self.attempt(|parser, open| {
                    parser.position.in_list = false;
                    Some(parser.blocks_until_end_of(&open.name))
                });
            }
            if matches!(kind, "footnotes" | "rearnotes") && is_block_element(name) {
                return self.attempt(|parser, open| parser.container(open));
            }
            if is_epub_note(open) || (kind == "toc" && is_block_element(name)) {
                self.skip_block();
                return Some(Vec::new());
            }
        }
        let can_be_title_page = matches!(
            name,
            "section"
                | "p"
                | "hr"
                | "pre"
                | "blockquote"
                | "ol"
                | "ul"
                | "li"
                | "dl"
                | "dt"
                | "dd"
                | "figure"
                | "figcaption"
                | "div"
                | "main"
        );
        if can_be_title_page && kind.contains("titlepage") {
            self.skip_block();
            return Some(Vec::new());
        }
        None
    }

    /// Index of the end tag for the start tag that is next.
    fn element_end(&mut self) -> usize {
        let tags = self.tags;
        self.ends.get_or_insert_with(|| element_ends(tags))[self.index].min(self.end)
    }

    fn skip_block(&mut self) {
        let is_void = matches!(self.peek(), Some(Tag::Open(open)) if open.name == "hr");
        self.index = if is_void {
            self.index + 1
        } else {
            (self.element_end() + 1).min(self.end)
        };
    }

    /// The first alternative with a known namespace, or else the default.
    fn epub_switch(&mut self) -> Option<Vec<Block>> {
        let mut chosen = None;
        loop {
            self.skip_blank_text();
            let Some(Tag::Open(open)) = self.peek() else {
                return None;
            };
            match open.name.as_str() {
                "case" => {
                    let end = self.element_end();
                    if open.attribute("required-namespace") == Some(crate::xml_tree::MATHML) {
                        self.index += 1;
                        let math = self.case_math()?;
                        if self.index != end {
                            return None;
                        }
                        chosen.get_or_insert(vec![Block::Para(math)]);
                    }
                    self.index = (end + 1).min(self.end);
                }
                "default" => break,
                _ => return None,
            }
        }
        self.index += 1;
        let default = self.blocks_until_end_of("default");
        self.skip_blank_text();
        if !matches!(self.peek(), Some(Tag::Close(name)) if name == "switch") {
            return None;
        }
        self.index += 1;
        Some(chosen.unwrap_or(default))
    }

    fn case_math(&mut self) -> Option<Vec<Inline>> {
        self.skip_blank_text();
        if !matches!(self.peek(), Some(Tag::Open(open)) if open.name == "math") {
            return None;
        }
        let mut math = Inlines::default();
        self.inline(&mut math);
        self.skip_blank_text();
        Some(math.into_vec())
    }

    fn skip_blank_text(&mut self) {
        while matches!(self.peek(), Some(Tag::Text(text)) if text.chars().all(is_space)) {
            self.index += 1;
        }
    }

    /// Text outside any paragraph. Tags that start nothing are skipped.
    fn loose_text(&mut self, out: &mut Vec<Block>) {
        let start = self.index;
        self.position.loose = true;
        let mut inlines = Inlines::default();
        while self.error.is_none() && self.inline(&mut inlines) {}
        if self.index == start {
            if let Some(tag) = self.peek()
                && !is_document_tag(tag)
            {
                if self.has_extension("raw_html") {
                    out.extend(
                        super::super::tags::render_separately(tag)
                            .into_iter()
                            .map(|html| Block::RawBlock("html".into(), html)),
                    );
                } else {
                    self.skip_tag();
                }
            }
            self.index += 1;
        }
        let inlines = if self.position.preformatted {
            inlines.into_vec()
        } else {
            inlines.trimmed()
        };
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
        items.shrink_to_fit();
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
            definitions.shrink_to_fit();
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
        let address = open.attribute("src").filter(|src| !src.is_empty())?;
        let Some(data) = address.strip_prefix("data:") else {
            let is_url = address
                .split_once(':')
                .is_some_and(|(scheme, _)| scheme.bytes().all(|byte| byte.is_ascii_alphanumeric()));
            // Pandoc does not load a frame with text for other programs.
            let is_empty = matches!(self.peek(), None | Some(Tag::Close(_)));
            if !is_url && is_empty {
                let frame = self.index - 1;
                self.missing
                    .insert(frame, Missing::Frame(address.to_owned()));
                if matches!(self.peek(), Some(Tag::Close(name)) if name == "iframe") {
                    self.index += 1;
                    self.skip_tags(frame..self.index);
                    return Some(Vec::new());
                }
            }
            return None;
        };
        let (kind, content) = data.split_once(',')?;
        let bytes = if kind.ends_with(";base64") {
            base64::engine::general_purpose::STANDARD
                .decode(content.trim())
                .ok()?
        } else {
            percent_decode(content)
        };
        self.index = (matching_end(self.tags_here(), self.index - 1) + 1).min(self.end);
        let source = String::from_utf8_lossy(&bytes);
        let tags = tokenize(&source);
        let notes = note_sources(&tags, self.has_extension("epub_html_exts"));
        let mut inner = Parser::new(&tags, &notes, self.extensions);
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
        let is_endnotes = is_endnotes(open, self.has_extension("epub_html_exts"));
        if !self.has_extension("native_divs") && !is_endnotes {
            return None;
        }
        let blocks = if is_endnotes {
            self.end_note_section(&open.name)
        } else {
            self.blocks_until_end_of(&open.name)
        };
        if is_endnotes && blocks.is_empty() {
            return Some(blocks);
        }
        match open.name.as_str() {
            "main" if open.attribute("role").is_none() => {
                attr.key_values.insert(0, ("role".into(), "main".into()));
            }
            name @ ("section" | "header" | "aside") if !is_endnotes => {
                attr.classes.insert(0, name.to_owned())
            }
            _ => {}
        }
        Some(vec![Block::Div(attr, blocks)])
    }

    /// What an end-note section holds besides its notes.
    fn end_note_section(&mut self, element: &str) -> Vec<Block> {
        let mut blocks = Vec::new();
        while self.error.is_none() && self.at_end_of(element).is_none() {
            let (start, kept) = (self.index, blocks.len());
            self.block(&mut blocks);
            let is_dropped =
                |block: &Block| matches!(block, Block::HorizontalRule | Block::OrderedList(..));
            if blocks[kept..].iter().any(is_dropped) {
                blocks.truncate(kept);
                // A reference in a note to another one that is not there is
                // no mistake.
                self.missing.split_off(&start);
            }
        }
        blocks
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
        let end = matching_end(self.tags_here(), self.index - 1).min(self.end);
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
        let (start, skipped) = (self.index, self.skipped_count());
        let Some(inlines) = self.inlines_until_end_of("pre") else {
            // There are paragraphs in it, or tags that belong nowhere.
            self.index = start;
            self.forget_skipped(skipped);
            return Some(self.blocks_until_end_of("pre"));
        };
        if inlines.is_empty() {
            return Some(Vec::new());
        }
        Some(vec![Block::Plain(inlines.into_vec())])
    }
}

/// Whether a tag belongs to the page rather than to its content.
fn is_document_tag(tag: &Tag) -> bool {
    match tag {
        Tag::Open(Open { name, .. }) | Tag::Close(name) => {
            matches!(name.as_str(), "html" | "head" | "body")
        }
        Tag::Text(_) | Tag::Comment(_) => false,
        Tag::Declaration(_) => true,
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

/// Headings do not take part in the EPUB vocabulary.
fn heading_attributes(open: &Open) -> Attr {
    let mut attr = attributes(open, &[]);
    attr.classes = words(open.attribute("class").unwrap_or_default());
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
