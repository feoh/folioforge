//! Block structure: headings, delimited blocks, lists and paragraphs.
//!
//! A construct that turns out to be malformed is not an error: the position
//! goes back to where it started and the text is read as something else.

use super::attributes::{Attributes, attribute_list};
use super::inlines::{inlines, macro_target};
use super::session::{Failure, Session, failure};
use super::{header, tables};
use crate::dokuwiki::builder::text;
use folio_core::model::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelimiter, ListNumberStyle, MathType,
    MetaValue, Table, Target,
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};

const ADMONITIONS: &[(&str, &str, &str)] = &[
    ("NOTE", "note", "Note"),
    ("TIP", "tip", "Tip"),
    ("IMPORTANT", "important", "Important"),
    ("CAUTION", "caution", "Caution"),
    ("WARNING", "warning", "Warning"),
];

/// What looking for a block counts for, besides the text it reads.
const BLOCK_COST: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Marker {
    Bullet(char, usize),
    Ordered(usize),
    Numbered,
    Callout,
    Term(usize),
}

impl Marker {
    /// Whether an item marked `inner` belongs to this list or one around it.
    fn encloses(self, inner: Self) -> bool {
        match (self, inner) {
            (Self::Bullet(mark, level), Self::Bullet(other, inner)) => {
                mark == other && inner <= level
            }
            (Self::Ordered(level), Self::Ordered(inner)) => inner <= level,
            _ => self == inner,
        }
    }
}

struct Section {
    /// As written, which may skip levels.
    level: i64,
    hard_breaks: bool,
}

/// A block before its title and attributes are attached.
enum Body {
    Comment,
    /// Attributes and title need a container around the blocks.
    Loose(Vec<Block>),
    /// The block is a container itself.
    Container(Attr, Vec<Block>),
    Code(Option<String>, String),
    Heading {
        level: i64,
        title: Vec<Inline>,
        name: String,
        /// The written level of a heading that starts a section.
        section: Option<i64>,
    },
    Table(Box<Table>),
    Figure(Inline),
    Admonition(usize, Vec<Block>),
    PageBreak,
}

struct Fenced<'t> {
    content: &'t str,
    closed: bool,
}

impl Fenced<'_> {
    /// The line ending before the closing fence is not part of a listing.
    fn code(&self, mut content: String) -> String {
        if self.closed && content.ends_with('\n') {
            content.pop();
        }
        content
    }
}

struct Parser<'t, 's, 'c> {
    text: &'t str,
    position: usize,
    session: &'s mut Session<'c>,
    markers: Vec<Marker>,
    /// Directly inside a list item, where a marker ends a paragraph.
    in_item: bool,
    has_sections: bool,
    only_paragraphs: bool,
    /// The block at hand is indented in its list item.
    indented: bool,
    /// The lines that close the delimited blocks around this point.
    fences: Vec<&'t str>,
    /// Where a delimited block was tried and found not to close, with the
    /// number of lists and the closing lines around it.
    unclosed: HashSet<(usize, usize, Vec<&'t str>)>,
    /// The last `]`, after which no attribute list can end.
    last_bracket: Option<usize>,
    /// The end of the line looked at last, and where that look began.
    line_end: Cell<(usize, usize)>,
    /// Read only up to a heading of this written level or above it.
    section_limit: Option<i64>,
    /// The sections around this point.
    sections: Vec<Section>,
}

pub(super) type Metadata = BTreeMap<String, MetaValue>;

/// Read a whole document. Text that is no block at all is an error.
pub(super) fn document(
    source: &str,
    session: &mut Session<'_>,
) -> Result<(Metadata, Vec<Block>), Failure> {
    let (metadata, position) = header::read(source, session)?;
    let mut parser = Parser::new(source, session);
    parser.position = position;
    let blocks = parser.blocks()?;
    parser.skip_void();
    parser.skip_attribute_entries();
    let rest = parser.rest();
    if rest.is_empty() {
        return Ok((metadata, blocks));
    }
    let excerpt: String = rest.chars().take(20).collect();
    Err(failure(format!(
        "unexpected {excerpt:?} at character {}",
        source.len() - rest.len()
    )))
}

impl<'t, 's, 'c> Parser<'t, 's, 'c> {
    fn new(text: &'t str, session: &'s mut Session<'c>) -> Self {
        Self {
            text,
            position: 0,
            session,
            markers: Vec::new(),
            in_item: false,
            has_sections: true,
            only_paragraphs: false,
            indented: false,
            fences: Vec::new(),
            unclosed: HashSet::new(),
            last_bracket: text.rfind(']'),
            line_end: Cell::new((0, 0)),
            section_limit: None,
            sections: Vec::new(),
        }
    }

    fn rest(&self) -> &'t str {
        &self.text[self.position..]
    }

    /// The attribute list that starts here.
    fn attribute_list(&self) -> Option<(Attributes, usize)> {
        self.last_bracket
            .filter(|last| *last > self.position)
            .and_then(|_| attribute_list(self.rest()))
    }

    /// An attribute list that has the rest of its line to itself.
    fn attribute_line(&self) -> Option<(Attributes, usize)> {
        if self.rest().starts_with("[[") {
            return None;
        }
        let (attributes, length) = self.attribute_list()?;
        self.rest()[length..]
            .starts_with('\n')
            .then_some((attributes, length + 1))
    }

    fn line(&self) -> &'t str {
        let (from, end) = self.line_end.get();
        if (from..end).contains(&self.position) {
            return &self.text[self.position..end];
        }
        let line = first_line(self.rest());
        self.line_end
            .set((self.position, self.position + line.len()));
        line
    }

    fn next_line(&mut self) {
        self.position = (self.position + self.line().len() + 1).min(self.text.len());
    }

    fn skip_blank_lines(&mut self) {
        while !self.rest().is_empty() && self.line().trim().is_empty() {
            self.next_line();
        }
    }

    fn skip_void(&mut self) {
        loop {
            self.skip_blank_lines();
            if !self.rest().starts_with("// ") {
                return;
            }
            self.next_line();
        }
    }

    fn skip_spaces(&mut self) {
        let rest = self.rest();
        self.position += rest.len() - rest.trim_start_matches([' ', '\t']).len();
    }

    fn blocks(&mut self) -> Result<Vec<Block>, Failure> {
        let mut output = Vec::new();
        loop {
            let start = self.position;
            self.skip_void();
            self.skip_attribute_entries();
            match self.block()? {
                Some(blocks) => output.extend(blocks),
                None => {
                    self.position = start;
                    return Ok(output);
                }
            }
        }
    }

    /// The blocks between two lines of `mark`. The closing line comes right
    /// after a block: past a blank line it would start a block of its own.
    fn enclosed_blocks(&mut self, mark: char, least: usize) -> Result<Option<Vec<Block>>, Failure> {
        let fence = self.line().trim_end();
        if self.indented || !is_run(fence, mark, least) || least == 2 && fence.len() != 2 {
            return Ok(None);
        }
        let start = self.position;
        let key = (start, self.markers.len(), self.fences.clone());
        if self.unclosed.contains(&key) {
            return Ok(None);
        }
        self.session.enter()?;
        let attributes = self.session.attributes.clone();
        let in_item = std::mem::replace(&mut self.in_item, false);
        let has_sections = std::mem::replace(&mut self.has_sections, false);
        self.fences.push(fence);
        self.next_line();
        let mut output = Vec::new();
        let closed = loop {
            if self.line().trim_end() == fence {
                self.next_line();
                break true;
            }
            self.skip_void();
            self.skip_attribute_entries();
            match self.block()? {
                Some(blocks) => output.extend(blocks),
                None => break false,
            }
        };
        self.fences.pop();
        self.in_item = in_item;
        self.has_sections = has_sections;
        self.session.leave();
        if closed {
            return Ok(Some(output));
        }
        self.session.charge(self.position - start)?;
        self.session.attributes = attributes;
        self.position = start;
        self.unclosed.insert(key);
        Ok(None)
    }

    fn skip_attribute_entries(&mut self) {
        while self.attribute_entry() {
            self.skip_void();
        }
    }

    fn block(&mut self) -> Result<Option<Vec<Block>>, Failure> {
        let start = self.position;
        self.session.charge(BLOCK_COST)?;
        let mut attributes = Attributes::default();
        let mut title = None;
        loop {
            let rest = self.rest();
            if let Some((identifier, length)) = block_anchor(rest) {
                attributes.identifier = identifier.to_owned();
                self.position += length;
            } else if let Some((list, length)) = self.attribute_line() {
                attributes.extend(list);
                self.position += length;
            } else if let Some(text) = title_line(self.line()) {
                title = title.or(Some(text));
                self.next_line();
            } else {
                break;
            }
            self.skip_void();
        }
        let body = if self.rest().is_empty() {
            None
        } else {
            let hard_breaks = self.session.hard_breaks;
            self.session.hard_breaks |= attributes.has_option("hardbreaks")
                || self.session.has_attribute("hardbreaks-option")
                || self.sections.iter().any(|section| section.hard_breaks);
            let body = self.body(&mut attributes)?;
            self.session.hard_breaks = hard_breaks;
            body
        };
        // A block that takes up no text would be found again without end.
        let Some(body) = body.filter(|_| self.position > start) else {
            self.position = start;
            return Ok(None);
        };
        let title = match title {
            Some(title) => Some(inlines(title, self.session)?),
            None => None,
        };
        let titled_section = match &body {
            Body::Heading { section, .. } if title.is_some() => *section,
            _ => None,
        };
        let mut blocks = self.finish(body, &attributes, title);
        if let (Some(level), Some(Block::Div(_, contents))) = (titled_section, blocks.first_mut()) {
            let limit = self.section_limit.replace(level);
            contents.extend(self.blocks()?);
            self.section_limit = limit;
        }
        Ok(Some(blocks))
    }

    fn attribute_entry(&mut self) -> bool {
        let Some((name, value, length)) = attribute_entry(self.rest()) else {
            return false;
        };
        self.session.set_attribute(&name, value);
        self.position += length;
        true
    }

    fn finish(
        &mut self,
        body: Body,
        attributes: &Attributes,
        title: Option<Vec<Inline>>,
    ) -> Vec<Block> {
        let mut attr = attributes.to_attr();
        let (extra, blocks) = match body {
            Body::Comment => return Vec::new(),
            Body::Table(mut table) => {
                if let Some(title) = title {
                    table.caption.long = vec![Block::Plain(title)];
                }
                attr.key_values.retain(|(key, _)| {
                    !matches!(key.as_str(), "cols" | "options" | "format" | "separator")
                });
                table.attr = attr;
                return vec![Block::Table(table)];
            }
            Body::Figure(image) => {
                let long = title.map_or_else(Vec::new, |title| vec![Block::Plain(title)]);
                let figure = Block::Figure(
                    Attr::empty(),
                    Caption { short: None, long },
                    vec![Block::Plain(vec![image])],
                );
                return wrap_first(vec![figure], attributes);
            }
            Body::Loose(blocks) => match title {
                Some(_) => (Attr::empty(), blocks),
                None => return wrap_first(blocks, attributes),
            },
            Body::Code(language, code) => {
                if title.is_none() {
                    attr.classes.extend(language);
                    return vec![Block::CodeBlock(attr, code)];
                }
                let code_attr = Attr {
                    classes: language.into_iter().collect(),
                    ..Attr::empty()
                };
                (Attr::empty(), vec![Block::CodeBlock(code_attr, code)])
            }
            Body::Heading {
                level,
                title: inlines,
                name,
                section: _,
            } => {
                if attr.identifier.is_empty() {
                    attr.identifier = name;
                }
                self.session
                    .define_reference(&attr.identifier, inlines.clone());
                if title.is_none() {
                    return vec![Block::Header(level, attr, inlines)];
                }
                (
                    Attr::empty(),
                    vec![Block::Header(level, Attr::empty(), inlines)],
                )
            }
            Body::Container(extra, blocks) => (extra, blocks),
            Body::Admonition(kind, blocks) => {
                let (_, class, label) = ADMONITIONS[kind];
                attr.classes.push(class.to_owned());
                let title = title.unwrap_or_else(|| vec![Inline::Str(label.to_owned())]);
                return vec![titled(attr, title, blocks)];
            }
            Body::PageBreak => {
                attr.classes.push("page-break".to_owned());
                attr.key_values.push(("wrapper".to_owned(), "1".to_owned()));
                (Attr::empty(), vec![Block::HorizontalRule])
            }
        };
        attr.classes.extend(extra.classes);
        if attr.identifier.is_empty() {
            attr.identifier = extra.identifier;
        }
        attr.key_values.extend(extra.key_values);
        vec![match title {
            Some(title) => titled(attr, title, blocks),
            None => Block::Div(attr, blocks),
        }]
    }

    fn body(&mut self, attributes: &mut Attributes) -> Result<Option<Body>, Failure> {
        let style = attributes.style().to_owned();
        if style == "comment" {
            return Ok(self.block()?.map(|_| Body::Comment));
        }
        self.indented = self.in_item && self.rest().starts_with(' ');
        if self.indented {
            self.skip_spaces();
        }
        let rest = self.rest();
        if rest.starts_with("////") && self.delimited('/', 4).is_some() {
            return Ok(Some(Body::Comment));
        }
        if self.only_paragraphs {
            return self.paragraph();
        }
        if let Some(body) = self.block_macro(attributes)? {
            return Ok(Some(body));
        }
        if let Some(fenced) = self.delimited('.', 4) {
            let mut content = fenced.content.to_owned();
            if !fenced.closed {
                content.push('\n');
            }
            return Ok(Some(Body::Code(None, content)));
        }
        if let Some(blocks) = self.enclosed_blocks('=', 4)? {
            let admonition = ADMONITIONS.iter().position(|(name, ..)| *name == style);
            return Ok(Some(match admonition {
                Some(kind) => Body::Admonition(kind, blocks),
                None => Body::Container(class_attr("example"), blocks),
            }));
        }
        if let Some(blocks) = self.enclosed_blocks('*', 4)? {
            return Ok(Some(Body::Container(class_attr("sidebar"), blocks)));
        }
        if let Some(body) = self.verbatim(&style, attributes)? {
            return Ok(Some(body));
        }
        if let Some(body) = self.heading(&style, attributes)? {
            return Ok(Some(body));
        }
        if let Some(body) = self.quotation(&style, attributes)? {
            return Ok(Some(body));
        }
        if let Some(Fenced {
            content: source, ..
        }) = self.delimited('+', 4)
        {
            if matches!(style.as_str(), "stem" | "latexmath" | "asciimath") {
                return Ok(Some(Body::Loose(vec![Block::Para(vec![Inline::Math(
                    MathType::DisplayMath,
                    source.to_owned(),
                )])])));
            }
            return Ok(Some(Body::Loose(self.session.raw_blocks(source)?)));
        }
        if let Some(blocks) = self.enclosed_blocks('-', 2)? {
            return Ok(Some(Body::Container(Attr::empty(), blocks)));
        }
        if admonition_label(self.line()).is_some() {
            return self.paragraph();
        }
        let line = self.line();
        if is_thematic_break(line) {
            self.next_line();
            return Ok(Some(Body::Loose(vec![Block::HorizontalRule])));
        }
        if line.trim_end() == "<<<" {
            self.next_line();
            return Ok(Some(Body::PageBreak));
        }
        if let Some((table, length)) =
            tables::table(self.rest(), attributes, self.session, &self.surroundings())?
        {
            self.position += length;
            return Ok(Some(Body::Table(Box::new(table))));
        }
        if let Some(body) = self.list(attributes)? {
            return Ok(Some(body));
        }
        if let Some(blocks) = self.description_list()? {
            return Ok(Some(Body::Loose(blocks)));
        }
        if !self.in_item && self.rest().starts_with(' ') {
            return Ok(Some(Body::Code(None, self.indented_text())));
        }
        self.paragraph()
    }

    /// A paragraph, which may be labeled as an admonition.
    fn paragraph(&mut self) -> Result<Option<Body>, Failure> {
        if let Some((kind, length)) = admonition_label(self.line()) {
            self.position += length;
            let content = self.paragraph_text();
            let content = inlines(content, self.session)?;
            return Ok(Some(Body::Admonition(kind, vec![Block::Para(content)])));
        }
        if self.cannot_be_paragraph() {
            return Ok(None);
        }
        let content = self.paragraph_text();
        let content = inlines(content, self.session)?;
        Ok(Some(Body::Loose(vec![Block::Para(content)])))
    }

    fn surroundings(&self) -> Surroundings {
        Surroundings(self.markers.clone(), self.in_item)
    }

    fn cannot_be_paragraph(&self) -> bool {
        let line = self.line();
        let text = line.trim_start_matches(['=', '#']);
        let is_heading = (1..=6).contains(&(line.len() - text.len())) && text.starts_with(' ');
        line.trim().is_empty()
            || self.ends_paragraph()
            || self
                .attribute_list()
                .is_some_and(|(_, length)| first_line(&self.rest()[length..]).trim().is_empty())
            || self.has_sections && is_heading
    }

    fn ends_paragraph(&self) -> bool {
        let line = self.line();
        if self.attribute_list().is_some_and(|(_, length)| {
            line.get(length..)
                .is_some_and(|after| after.trim().is_empty())
        }) {
            return true;
        }
        if is_run(line, '/', 4) || self.fences.contains(&line.trim_end()) {
            return true;
        }
        self.in_item
            && (line.trim_end() == "+"
                || marker(line).is_some()
                || term_marks(line).next().is_some())
    }

    /// The lines from here to the end of the paragraph. The first line always
    /// belongs to it.
    fn paragraph_text(&mut self) -> &'t str {
        let start = self.position;
        self.next_line();
        while !self.rest().is_empty() {
            let line = self.line();
            if line.trim().is_empty() || self.ends_paragraph() {
                break;
            }
            self.next_line();
        }
        self.text[start..self.position].trim_end_matches('\n')
    }

    /// The lines from here to a blank one, whatever they look like.
    fn unbroken_lines(&mut self) -> &'t str {
        let start = self.position;
        while !self.line().trim().is_empty() && !self.line().starts_with("// ") {
            self.next_line();
        }
        let end = self.position;
        if !self.rest().is_empty() && self.line().trim().is_empty() {
            self.next_line();
        }
        self.text[start..end].trim_end_matches('\n')
    }

    fn indented_text(&mut self) -> String {
        let start = self.position;
        while self.line().starts_with(' ') && !self.line().trim().is_empty() {
            self.next_line();
        }
        let text = &self.text[start..self.position];
        let indent = text
            .lines()
            .map(|line| line.len() - line.trim_start_matches(' ').len())
            .min()
            .unwrap_or(0);
        let mut output = String::new();
        for line in text.lines() {
            output.push_str(&line[indent..]);
            output.push('\n');
        }
        output
    }

    /// The content of a block between two lines of `mark`: at least four, or
    /// two when `mark` is the short fence.
    fn delimited(&mut self, mark: char, least: usize) -> Option<Fenced<'t>> {
        let fence = self.line().trim_end();
        if !is_run(fence, mark, least) || least == 2 && fence.len() != 2 {
            return None;
        }
        let open_ended = matches!(mark, '-' | '.' | '+' | '/') && least > 2;
        self.fenced(fence, open_ended)
    }

    /// The lines after this one up to `fence`. Verbatim blocks may run to the
    /// end of the text instead.
    fn fenced(&mut self, fence: &str, open_ended: bool) -> Option<Fenced<'t>> {
        let start = self.position;
        self.next_line();
        let content = self.position;
        while !self.rest().is_empty() {
            let end = self.position;
            let line = self.line().trim_end();
            self.next_line();
            if line == fence {
                return Some(Fenced {
                    content: &self.text[content..end],
                    closed: true,
                });
            }
        }
        if open_ended {
            return Some(Fenced {
                content: &self.text[content..],
                closed: false,
            });
        }
        self.position = start;
        None
    }

    fn verbatim(&mut self, style: &str, attributes: &Attributes) -> Result<Option<Body>, Failure> {
        let language = Some(attributes.positional(1))
            .filter(|language| !language.is_empty())
            .map(str::to_owned);
        if style == "literal" {
            let mut text = self.unbroken_lines().to_owned();
            text.push('\n');
            return Ok(Some(Body::Code(None, text)));
        }
        if let Some(fenced) = self.delimited('-', 4) {
            let content = self.with_includes(fenced.content)?;
            return Ok(Some(Body::Code(
                language,
                marked_callouts(&fenced.code(content)),
            )));
        }
        if matches!(style, "source" | "listing") {
            let code = marked_callouts(self.unbroken_lines());
            return Ok(Some(Body::Code(language, code)));
        }
        if self.line().starts_with("```") {
            let line = self.line();
            let info = line.trim_start_matches('`');
            let fence = &line[..line.len() - info.len()];
            let info = Some(info.trim())
                .filter(|info| !info.is_empty())
                .map(str::to_owned);
            let code = self
                .fenced(fence, true)
                .map(|fenced| marked_callouts(&fenced.code(fenced.content.to_owned())))
                .unwrap_or_default();
            return Ok(Some(Body::Code(info, code)));
        }
        Ok(None)
    }

    /// Listings may include files. The path is all an include may hold here.
    fn with_includes(&mut self, content: &str) -> Result<String, Failure> {
        if !content.contains("include::") {
            return Ok(content.to_owned());
        }
        let mut output = String::new();
        for line in content.split_inclusive('\n') {
            let target = line
                .trim_end()
                .strip_prefix("include::")
                .and_then(|include| include.strip_suffix("[]"))
                .filter(|target| !target.is_empty() && !target.contains([' ', '[', ']']));
            match target {
                Some(target) => {
                    let (_, _, included) = self.session.include(target)?;
                    output.push_str(&included);
                    if !included.ends_with('\n') {
                        output.push('\n');
                    }
                }
                None => output.push_str(line),
            }
        }
        Ok(output)
    }

    fn quotation(&mut self, style: &str, attributes: &Attributes) -> Result<Option<Body>, Failure> {
        let styled = matches!(style, "quote" | "verse");
        let hard_breaks = self.session.hard_breaks;
        self.session.hard_breaks |= style == "verse";
        let blocks = match self.enclosed_blocks('_', 4)? {
            None if styled => self.enclosed_blocks('-', 2)?,
            blocks => blocks,
        };
        let mut blocks = match blocks {
            Some(blocks) => blocks,
            None if styled && !self.cannot_be_paragraph() => match self.paragraph()? {
                Some(body) => self.finish(body, &Attributes::default(), None),
                None => Vec::new(),
            },
            None => {
                self.session.hard_breaks = hard_breaks;
                return Ok(None);
            }
        };
        self.session.hard_breaks = hard_breaks;
        let source = attributes.positional.get(1..).unwrap_or_default();
        if styled && source.iter().any(|entry| !entry.is_empty()) {
            let line = format!("\u{2014} {}", source.join(", "));
            blocks.push(Block::Para(text(&line).0));
        }
        Ok(Some(Body::Loose(vec![Block::BlockQuote(blocks)])))
    }

    fn block_macro(&mut self, attributes: &mut Attributes) -> Result<Option<Body>, Failure> {
        let rest = self.rest();
        let Some((name, after)) = ["image", "video", "audio", "toc", "include"]
            .iter()
            .find_map(|name| {
                rest.strip_prefix(name)
                    .and_then(|after| after.strip_prefix("::"))
                    .map(|after| (*name, after))
            })
        else {
            return Ok(None);
        };
        let Some((target, target_length)) = macro_target(after) else {
            return Ok(None);
        };
        let Some((own, length)) = attribute_list(&after[target_length..]) else {
            return Ok(None);
        };
        self.position += name.len() + 2 + target_length + length;
        if name == "include" {
            let (path, blocks) = self.session.include_document(&target)?;
            let mut key_values: Vec<(String, String)> = own.named.into_iter().collect();
            key_values.push(("path".to_owned(), path));
            return Ok(Some(Body::Container(
                Attr {
                    key_values,
                    ..class_attr("included")
                },
                blocks,
            )));
        }
        let identifier = std::mem::take(&mut attributes.identifier);
        let block_roles = std::mem::take(&mut attributes.roles);
        let block_options = attributes.named.remove("options");
        let outer = std::mem::take(&mut attributes.named);
        attributes.identifier = own.identifier.clone();
        if !identifier.is_empty() {
            attributes.identifier = identifier;
        }
        attributes.roles.clone_from(&own.roles);
        attributes.roles.extend(block_roles);
        attributes.named.clone_from(&own.named);
        attributes.named.extend(outer);
        if let Some(options) = block_options {
            attributes.add_options(&options);
        }
        Ok(Some(match name {
            "toc" => Body::Container(
                Attr {
                    identifier: "toc".to_owned(),
                    ..Attr::empty()
                },
                Vec::new(),
            ),
            "image" => Body::Figure(self.session.image(&target, &own, Attr::empty())),
            _ => Body::Loose(vec![Block::Plain(vec![Inline::Image(
                Attr::empty(),
                text(&target).0,
                Target {
                    url: target.clone(),
                    title: String::new(),
                },
            )])]),
        }))
    }

    fn heading(&mut self, style: &str, attributes: &Attributes) -> Result<Option<Body>, Failure> {
        let discrete = style == "discrete";
        if !discrete && !self.has_sections {
            return Ok(None);
        }
        let line = self.line();
        let Some(mark) = line.chars().next().filter(|mark| matches!(mark, '=' | '#')) else {
            return Ok(None);
        };
        let title = line.trim_start_matches(mark);
        let marks = line.len() - title.len();
        if !(2..=6).contains(&marks) || !title.starts_with(' ') {
            return Ok(None);
        }
        let mut level = i64::try_from(marks - 1).unwrap_or(1);
        if !discrete && self.section_limit.is_some_and(|limit| level <= limit) {
            return Ok(None);
        }
        let section = (!discrete).then_some(level);
        self.next_line();
        let source = title;
        let title = inlines(source, self.session)?;
        if !discrete {
            self.sections.retain(|open| open.level < level);
            let enclosing = self.sections.last().map_or(0, |open| open.level);
            self.sections.push(Section {
                level,
                hard_breaks: attributes.has_option("hardbreaks"),
            });
            level = enclosing + 1;
        }
        let name = if discrete || !attributes.identifier.is_empty() {
            String::new()
        } else {
            self.session.naming = true;
            let words = inlines(source, self.session)?;
            self.session.naming = false;
            self.session.section_identifier(&words)
        };
        Ok(Some(Body::Heading {
            level,
            title,
            name,
            section,
        }))
    }

    fn list(&mut self, attributes: &mut Attributes) -> Result<Option<Body>, Failure> {
        let line = self.line();
        let Some((marker_kind, _)) = marker(line) else {
            return Ok(None);
        };
        let is_indented_number =
            marker_kind == Marker::Numbered && self.markers.is_empty() && line.starts_with(' ');
        if is_indented_number || self.markers.iter().any(|open| open.encloses(marker_kind)) {
            return Ok(None);
        }
        let first_number = line
            .trim_start()
            .split('.')
            .next()
            .and_then(|digits| digits.parse::<i64>().ok());
        self.session.enter()?;
        self.markers.push(marker_kind);
        let mut items = Vec::new();
        while let Some((_, length)) = marker(self.line()).filter(|(kind, _)| *kind == marker_kind) {
            self.position += length;
            self.skip_spaces();
            let checkbox = checkbox(self.rest());
            if checkbox.is_some() {
                self.position += 3;
                self.skip_spaces();
            }
            let mut item = self.item()?;
            if let Some(checked) = checkbox
                && (matches!(marker_kind, Marker::Bullet(..)) || !items.is_empty())
            {
                check_item(&mut item, checked);
            }
            items.push(item);
        }
        self.markers.pop();
        self.session.leave();
        if let Marker::Bullet(..) = marker_kind {
            return Ok(Some(Body::Loose(vec![Block::BulletList(items)])));
        }
        let mut numbering = ListAttributes {
            start: 1,
            style: ListNumberStyle::DefaultStyle,
            delimiter: ListNumberDelimiter::DefaultDelim,
        };
        if marker_kind == Marker::Callout {
            return Ok(Some(Body::Container(
                class_attr("callout-list"),
                vec![Block::OrderedList(numbering, items)],
            )));
        }
        numbering.style = match attributes.style() {
            "arabic" | "decimal" => ListNumberStyle::Decimal,
            "loweralpha" => ListNumberStyle::LowerAlpha,
            "upperalpha" => ListNumberStyle::UpperAlpha,
            "lowerroman" => ListNumberStyle::LowerRoman,
            "upperroman" => ListNumberStyle::UpperRoman,
            _ => ListNumberStyle::DefaultStyle,
        };
        let start = attributes.named.remove("start");
        numbering.start = first_number
            .filter(|_| marker_kind == Marker::Numbered)
            .or_else(|| start?.parse().ok())
            .unwrap_or(1);
        Ok(Some(Body::Loose(vec![Block::OrderedList(
            numbering, items,
        )])))
    }

    /// The blocks of a list item, up to a blank line or another marker.
    fn item(&mut self) -> Result<Vec<Block>, Failure> {
        let in_item = std::mem::replace(&mut self.in_item, true);
        let has_sections = std::mem::replace(&mut self.has_sections, false);
        let mut output = Vec::new();
        while self.attribute_entry() {}
        while !self.rest().is_empty() {
            while self.line().trim_end() == "+" {
                self.next_line();
            }
            let line = self.line();
            if line.trim().is_empty() {
                break;
            }
            match self.block()? {
                Some(blocks) => output.extend(blocks),
                None => break,
            }
        }
        self.in_item = in_item;
        self.has_sections = has_sections;
        Ok(output)
    }

    /// The term that starts `line`, when a list of its level can start or
    /// continue here: the number of colons and the length of the term.
    fn term(&self, line: &str) -> Option<(usize, usize)> {
        let innermost = self.markers.last();
        term_marks(line).find(|(colons, _)| {
            let known = self.markers.contains(&Marker::Term(*colons));
            *colons == 2 || known || self.in_item && innermost == Some(&Marker::Term(colons - 1))
        })
    }

    fn description_list(&mut self) -> Result<Option<Vec<Block>>, Failure> {
        let Some((colons, end)) = self.term(self.line()) else {
            return Ok(None);
        };
        let kind = Marker::Term(colons);
        let is_open = self
            .markers
            .iter()
            .rev()
            .take_while(|open| matches!(open, Marker::Term(_)))
            .any(|open| *open == kind);
        if is_open {
            return Ok(None);
        }
        self.session.enter()?;
        self.markers.push(kind);
        let mut items = Vec::new();
        let mut next = Some(end);
        while let Some(end) = next {
            let term = inlines(&self.line()[..end], self.session)?;
            self.position += end + colons;
            self.skip_spaces();
            if self.rest().starts_with('\n') {
                self.position += 1;
                if !self.line().trim().is_empty() {
                    self.skip_spaces();
                }
            }
            let description = self.item()?;
            items.push((term, vec![description]));
            self.skip_blank_lines();
            next = self
                .term(self.line())
                .filter(|(level, _)| *level == colons)
                .map(|(_, end)| end);
        }
        self.markers.pop();
        self.session.leave();
        Ok(Some(vec![Block::DefinitionList(items)]))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum CellContent {
    Paragraphs,
    /// Any block, in a list item that surrounds the table.
    Styled,
    Any,
}

/// The lists around a table, whose markers still count in its cells.
pub(super) struct Surroundings(Vec<Marker>, bool);

impl Surroundings {
    /// The blocks of a table cell. What is no block is dropped.
    pub fn cell_blocks(
        &self,
        source: &str,
        content: CellContent,
        session: &mut Session<'_>,
    ) -> Result<Vec<Block>, Failure> {
        session.enter()?;
        session.charge(source.len())?;
        let mut parser = Parser::new(source, session);
        parser.markers.clone_from(&self.0);
        parser.in_item = self.1 && content != CellContent::Any;
        parser.only_paragraphs = content == CellContent::Paragraphs;
        let mut blocks = Vec::new();
        loop {
            if blocks.is_empty() || !parser.in_item {
                parser.skip_void();
            }
            if content != CellContent::Paragraphs {
                parser.skip_attribute_entries();
            }
            match parser.block()? {
                Some(found) => blocks.extend(found),
                None => break,
            }
        }
        session.leave();
        Ok(blocks)
    }
}

/// Show the callouts `<1>` and `<.>` at the ends of lines as circled numbers.
fn marked_callouts(code: &str) -> String {
    let mut output = String::with_capacity(code.len());
    let mut last = 0_u32;
    for (index, line) in code.split('\n').enumerate() {
        if index > 0 {
            output.push('\n');
        }
        let mut labels = Vec::new();
        let mut text = line;
        while let Some((before, label)) = text
            .trim_end()
            .strip_suffix('>')
            .and_then(|text| text.rsplit_once('<'))
            .filter(|(_, label)| {
                *label == "." || !label.is_empty() && label.bytes().all(|ch| ch.is_ascii_digit())
            })
        {
            labels.push(label);
            text = before;
        }
        if labels.is_empty() {
            output.push_str(line);
            continue;
        }
        output.push_str(text.trim_end());
        for label in labels.into_iter().rev() {
            last = label.parse().unwrap_or(last.saturating_add(1));
            match char::from_u32(0x245f + last.min(21)).filter(|_| last <= 20) {
                Some(circled) => output.extend([' ', circled]),
                None => output.push_str(&format!("<{last}>")),
            }
        }
    }
    output
}

/// Runs of colons that could end a term: their lengths and positions.
fn term_marks(line: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let start = from + line[from..].find("::")?;
            let after = line[start..].trim_start_matches(':');
            from = line.len() - after.len();
            if after.is_empty() || after.starts_with([' ', '\t']) {
                return Some((from - start, start));
            }
        }
    })
}

fn first_line(source: &str) -> &str {
    source.split('\n').next().unwrap_or_default()
}

fn is_run(line: &str, mark: char, least: usize) -> bool {
    line.len() >= least && line.chars().all(|ch| ch == mark)
}

fn class_attr(class: &str) -> Attr {
    Attr {
        classes: vec![class.to_owned()],
        ..Attr::empty()
    }
}

fn titled(attr: Attr, title: Vec<Inline>, blocks: Vec<Block>) -> Block {
    let mut contents = vec![Block::Div(class_attr("title"), vec![Block::Para(title)])];
    contents.extend(blocks);
    Block::Div(attr, contents)
}

fn wrap_first(mut blocks: Vec<Block>, attributes: &Attributes) -> Vec<Block> {
    if attributes.has_formatting()
        && let Some(first) = blocks.first_mut()
    {
        let inner = std::mem::replace(first, Block::HorizontalRule);
        *first = Block::Div(attributes.to_wrapper(), vec![inner]);
    }
    blocks
}

fn block_anchor(source: &str) -> Option<(&str, usize)> {
    if !source.starts_with("[[") {
        return None;
    }
    let line = first_line(source);
    let identifier = line.strip_prefix("[[")?.strip_suffix("]]")?;
    (!identifier.is_empty() && !identifier.contains(|ch: char| ch.is_whitespace() || ch == ']'))
        .then_some((identifier, (line.len() + 1).min(source.len())))
}

fn title_line(line: &str) -> Option<&str> {
    line.strip_prefix('.')
        .filter(|title| !title.starts_with(|ch: char| ch.is_whitespace() || ch == '.'))
        .filter(|title| !title.is_empty())
}

type AttributeEntry = (String, Option<Option<String>>, usize);

/// `:name: value` or `:!name:`. A backslash continues the value.
pub(super) fn attribute_entry(source: &str) -> Option<AttributeEntry> {
    let body = source.strip_prefix(':')?;
    let (unset, body) = match body.strip_prefix('!') {
        Some(body) => (true, body),
        None => (false, body),
    };
    let end = body.find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')))?;
    let name = &body[..end];
    if name.is_empty() || name.starts_with('-') {
        return None;
    }
    let mut rest = body[end..].strip_prefix(':')?;
    if unset {
        rest = rest.trim_start_matches(' ');
        if !rest.is_empty() && !rest.starts_with('\n') {
            return None;
        }
        let length = source.len() - rest.strip_prefix('\n').unwrap_or(rest).len();
        return Some((name.to_owned(), None, length));
    }
    rest = rest.trim_start_matches(' ');
    let mut value = String::new();
    loop {
        let line = first_line(rest);
        rest = rest[line.len()..].strip_prefix('\n').unwrap_or_default();
        match line.strip_suffix('\\') {
            Some(line) if !rest.is_empty() => {
                value.push_str(line);
                rest = rest.trim_start_matches(' ');
            }
            _ => {
                value.push_str(line);
                break;
            }
        }
    }
    let value = (!value.is_empty()).then_some(value);
    Some((name.to_owned(), Some(value), source.len() - rest.len()))
}

fn admonition_label(line: &str) -> Option<(usize, usize)> {
    ADMONITIONS
        .iter()
        .enumerate()
        .find_map(|(index, (name, ..))| {
            let after = line.strip_prefix(name)?.strip_prefix(':')?;
            let content = after.trim_start_matches(' ');
            (content.len() < after.len() && !content.is_empty())
                .then_some((index, line.len() - content.len()))
        })
}

fn is_thematic_break(line: &str) -> bool {
    let line = line.trim_end();
    if line == "'''" {
        return true;
    }
    let mark = match line.chars().next() {
        Some(mark @ ('-' | '*')) => mark,
        _ => return false,
    };
    line.chars().filter(|ch| *ch == mark).count() == 3
        && line.chars().all(|ch| ch == mark || ch == ' ')
}

/// The list marker that starts `line` and the bytes before the item's text.
fn marker(line: &str) -> Option<(Marker, usize)> {
    let body = line.trim_start_matches(' ');
    let first = body.chars().next()?;
    let (kind, rest) = match first {
        '*' | '-' => {
            let rest = body.trim_start_matches(first);
            (Marker::Bullet(first, body.len() - rest.len()), rest)
        }
        '.' => {
            let rest = body.trim_start_matches('.');
            (Marker::Ordered(body.len() - rest.len()), rest)
        }
        '0'..='9' => (
            Marker::Numbered,
            body.trim_start_matches(|ch: char| ch.is_ascii_digit())
                .strip_prefix('.')?,
        ),
        '<' => {
            let (label, rest) = body[1..].split_once('>')?;
            let valid =
                label == "." || !label.is_empty() && label.chars().all(|ch| ch.is_ascii_digit());
            if !valid {
                return None;
            }
            (Marker::Callout, rest)
        }
        _ => return None,
    };
    let content = rest.trim_start_matches([' ', '\t']);
    (content.len() < rest.len() && !content.is_empty())
        .then_some((kind, line.len() - rest.len() + 1))
}

fn checkbox(source: &str) -> Option<bool> {
    let checked = match source.get(..3)? {
        "[ ]" => false,
        "[x]" | "[*]" => true,
        _ => return None,
    };
    source[3..].starts_with(' ').then_some(checked)
}

fn check_item(item: &mut Vec<Block>, checked: bool) {
    let mark = Inline::Str(if checked { "\u{2612}" } else { "\u{2610}" }.to_owned());
    match item.first_mut() {
        Some(Block::Para(inlines)) => {
            inlines.splice(..0, [mark, Inline::Space]);
        }
        _ => item.insert(0, Block::Para(vec![mark])),
    }
}
