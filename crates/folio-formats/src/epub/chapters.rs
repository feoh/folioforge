//! Division of a document into chapters.

use super::{
    raw_html,
    walk::{self, Rewrite},
};
use crate::{
    html::{
        book::{Place, PlaceNaming},
        contents::Entry,
        flow::{Flow, Heading, Section},
        output_identifier,
    },
    layout::blocks::stays_container,
    registry::FormatOptions,
    tiki::identifiers::{IdentifierOptions, IdentifierRegistry, inline_list_to_identifier},
};
use folio_core::model::{Attr, Block, Inline, MetaValue, Table};
use std::collections::{BTreeMap, HashMap, HashSet, hash_map};

/// Give every section an identifier, and all identifiers the form that XML
/// requires. The writer's extensions tell how an identifier is made from the
/// title of a heading that is in no other block. These headings come first, but
/// none gets an identifier that another heading was given.
pub(super) fn identify_sections(blocks: &mut [Block], options: &FormatOptions) {
    walk::blocks(blocks, &mut XmlIdentifiers);
    let mut used = IdentifierRegistry::default();
    crate::xml_doc::visit_blocks(blocks, &mut |block| {
        if let Block::Header(_, attr, _) = block {
            used.reserve(&attr.identifier);
        }
    });
    let options = IdentifierOptions {
        auto: true,
        gfm: options.has_extension("gfm_auto_identifiers", false),
        ascii: options.has_extension("ascii_identifiers", false),
    };
    for block in blocks.iter_mut() {
        if let Block::Header(_, attr, title) = block
            && attr.identifier.is_empty()
        {
            // Pandoc leaves a made identifier as it is, even when
            // GitHub's style starts it with a digit or a hyphen.
            attr.identifier = used.register(options, title);
        }
    }
    // Pandoc counts the sections inside other blocks apart and can write an
    // identifier twice in a chapter, which is not valid XHTML.
    let mut names = SectionNames {
        avoided: given_identifiers(blocks),
        ..SectionNames::default()
    };
    identify(blocks, &mut names, false);
}

/// The identifiers of headings and of the Divs that are sections.
fn given_identifiers(blocks: &[Block]) -> HashSet<String> {
    let mut given = HashSet::new();
    crate::xml_doc::visit_blocks(blocks, &mut |block| {
        let identifier = match block {
            Block::Header(_, attr, _) => &attr.identifier,
            Block::Div(attr, children) if becomes_section(attr, children) => &attr.identifier,
            _ => return,
        };
        if !identifier.is_empty() {
            given.insert(identifier.clone());
        }
    });
    given
}

/// Name the sections that have no identifier, those inside a section before
/// the section itself.
pub(super) fn identify_inner_sections_first(blocks: &mut [Block]) {
    identify(blocks, &mut SectionNames::default(), false);
}

#[derive(Default)]
struct SectionNames {
    used: IdentifierRegistry,
    /// Identifiers that no section may get.
    avoided: HashSet<String>,
}

impl SectionNames {
    fn name(&mut self, attr: &mut Attr, title: &[Inline]) {
        if attr.identifier.is_empty() {
            let options = IdentifierOptions {
                auto: true,
                ..IdentifierOptions::default()
            };
            attr.identifier = self.used.register(options, title);
            while self.avoided.contains(&attr.identifier) {
                attr.identifier = self.used.register(options, title);
            }
        } else {
            self.used.reserve(&attr.identifier);
        }
    }

    /// Name the open sections that a heading at `level` ends.
    fn close(&mut self, open: &mut Vec<OpenSection<'_>>, level: i64) {
        while open.last().is_some_and(|(last, ..)| *last >= level) {
            if let Some((_, attr, title)) = open.pop() {
                self.name(attr, title);
            }
        }
    }
}

/// Lists, quotations and the like keep their headings as they are. There, only
/// a Div with class `section` is a section.
impl Rewrite for SectionNames {
    fn block(&mut self, block: &mut Block) {
        if let Block::Div(attr, children) = block
            && attr.classes.first().is_some_and(|class| class == "section")
            && let Some(Block::Header(_, _, title)) = children.first()
        {
            self.name(attr, title);
        }
    }
}

type OpenSection<'a> = (i64, &'a mut Attr, &'a [Inline]);

/// A heading leaves its name to a Div with an identifier that only holds its
/// section.
fn identify(blocks: &mut [Block], names: &mut SectionNames, first_is_identified: bool) {
    // A section ends before the next one that is not deeper.
    let mut open: Vec<OpenSection<'_>> = Vec::new();
    for (index, block) in blocks.iter_mut().enumerate() {
        if let Some(level) = leading_level(block) {
            names.close(&mut open, level);
        }
        match block {
            Block::Header(level, attr, title) => {
                walk::inlines(title, names);
                if index > 0 || !first_is_identified {
                    open.push((*level, attr, title));
                }
            }
            Block::Div(attr, children) => {
                let names_section = !attr.identifier.is_empty() && becomes_section(attr, children);
                identify(children, names, names_section);
                if names_section {
                    names.used.reserve(&attr.identifier);
                }
            }
            other => walk::blocks(std::slice::from_mut(other), names),
        }
    }
    names.close(&mut open, i64::MIN);
}

fn becomes_section(attr: &Attr, blocks: &[Block]) -> bool {
    if stays_container(attr) {
        return false;
    }
    let Some((Block::Header(level, _, _), rest)) = blocks.split_first() else {
        return false;
    };
    rest.iter()
        .all(|block| leading_level(block).is_none_or(|other| other > *level))
}

fn leading_level(mut block: &Block) -> Option<i64> {
    loop {
        match block {
            Block::Header(level, _, _) => return Some(*level),
            Block::Div(_, children) => block = children.first()?,
            _ => return None,
        }
    }
}

/// XML identifiers start with a letter.
fn xml_identifier(identifier: &str) -> String {
    output_identifier(identifier, false)
}

struct XmlIdentifiers;

fn fix_identifier(attr: &mut Attr) {
    if !attr.identifier.is_empty() {
        attr.identifier = xml_identifier(&attr.identifier);
    }
}

impl Rewrite for XmlIdentifiers {
    fn block(&mut self, block: &mut Block) {
        super::walk::visit_block_attributes(block, &mut fix_identifier);
    }

    fn inline(&mut self, inline: &mut Inline) {
        super::walk::visit_inline_attributes(inline, &mut fix_identifier);
        if let Inline::Link(_, _, target) = inline
            && let Some(fragment) = target.url.strip_prefix('#')
            && !fragment.is_empty()
        {
            target.url = format!("#{}", xml_identifier(fragment));
        }
    }
}

pub(super) fn title_identifier(title: &[Inline]) -> String {
    inline_list_to_identifier(IdentifierOptions::default(), title)
}

/// Put the text before the first section into a chapter named like the book.
pub(super) fn add_first_heading(blocks: &mut Vec<Block>, title: Vec<Inline>) {
    let starts_with_section = match blocks.first() {
        Some(Block::Header(1, _, _)) => true,
        Some(Block::Div(_, children)) => matches!(children.first(), Some(Block::Header(..))),
        _ => false,
    };
    if starts_with_section {
        return;
    }
    let mut attr = Attr::empty();
    attr.classes.push("unnumbered".into());
    blocks.insert(0, Block::Header(1, attr, title));
}

/// Start a new chapter at every section up to `level`.
pub(super) fn split(flows: Vec<Flow<'_>>, level: i64) -> Vec<Vec<Flow<'_>>> {
    let mut chapters = Vec::new();
    split_into(flows, level, &mut chapters);
    chapters
}

fn split_into<'a>(flows: Vec<Flow<'a>>, level: i64, chapters: &mut Vec<Vec<Flow<'a>>>) {
    let mut current = Vec::new();
    for flow in flows {
        match flow {
            Flow::Section(section) if section.heading.level <= level => {
                if !current.is_empty() {
                    chapters.push(std::mem::take(&mut current));
                }
                let mut children = section.children;
                let kept = children
                    .iter()
                    .position(|child| starts_chapter(child, level))
                    .unwrap_or(children.len());
                let rest = children.split_off(kept);
                chapters.push(vec![Flow::Section(Section {
                    children,
                    ..section
                })]);
                split_into(rest, level, chapters);
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        chapters.push(current);
    }
}

fn starts_chapter(flow: &Flow<'_>, level: i64) -> bool {
    matches!(flow, Flow::Section(section) if section.heading.level <= level)
}

/// Where links to each identifier lead. The first place counts.
#[derive(Default)]
pub(super) struct FileIndex {
    pub places: HashMap<String, Place>,
    /// The same for sections alone, which may share identifiers with others.
    /// The contents lead there.
    pub sections: HashMap<String, Place>,
    /// Identifiers that Pandoc does not look up. They only count if no other
    /// place has them.
    unlisted: HashMap<String, Place>,
    /// Identifiers in text that the pages leave out, as Pandoc does. They come
    /// last, because a link to them leads nowhere.
    left_out: HashMap<String, Place>,
}

/// Whether the pages show what is inside an element.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Inside {
    Text,
    Note,
    /// A note in a note, or the description of an image.
    LeftOut,
}

impl FileIndex {
    /// The places of all identifiers, given the text of each file.
    pub(super) fn new<'a>(chapters: impl Iterator<Item = (&'a [Flow<'a>], &'a str)>) -> Self {
        let mut index = Self::default();
        for (flows, file) in chapters {
            index.add_flows(flows, file);
        }
        for (identifier, place) in std::mem::take(&mut index.unlisted) {
            match index.places.entry(identifier) {
                hash_map::Entry::Vacant(entry) => {
                    entry.insert(place);
                }
                hash_map::Entry::Occupied(mut entry) if entry.get().naming == PlaceNaming::File => {
                    let known = &mut entry.get_mut().repeated_in;
                    known.extend(place.repeated_in);
                    known.insert(place.file);
                }
                hash_map::Entry::Occupied(_) => {}
            }
        }
        for (identifier, place) in std::mem::take(&mut index.left_out) {
            index.places.entry(identifier).or_insert(place);
        }
        index
    }

    /// The identifiers in the metadata, which are in no file of the text.
    pub(super) fn of_metadata(metadata: &BTreeMap<String, MetaValue>) -> HashMap<String, Place> {
        let mut index = Self::default();
        for value in metadata.values() {
            index.add_metadata(value);
        }
        index.shown()
    }

    /// The identifiers in a title.
    pub(super) fn of_title(title: &[Inline]) -> HashMap<String, Place> {
        let mut index = Self::default();
        index.add_inlines(title, "", Inside::Text);
        index.shown()
    }

    fn shown(mut self) -> HashMap<String, Place> {
        self.places.extend(self.unlisted);
        self.places
    }

    fn add_metadata(&mut self, value: &MetaValue) {
        match value {
            MetaValue::Map(fields) => fields.values().for_each(|value| self.add_metadata(value)),
            MetaValue::List(values) => values.iter().for_each(|value| self.add_metadata(value)),
            MetaValue::Blocks(blocks) => self.add_blocks(blocks, "", Inside::Text),
            MetaValue::Inlines(inlines) => self.add_inlines(inlines, "", Inside::Text),
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
    }

    fn add(&mut self, identifier: &str, file: &str, naming: PlaceNaming, inside: Inside) {
        if identifier.is_empty() {
            return;
        }
        let (places, naming) = if inside == Inside::LeftOut {
            if naming == PlaceNaming::OtherFile {
                return;
            }
            (&mut self.left_out, PlaceNaming::LeftOut)
        } else if naming == PlaceNaming::OtherFile {
            (&mut self.unlisted, naming)
        } else {
            (&mut self.places, naming)
        };
        if let Some(place) = places.get_mut(identifier) {
            // A link has no prefix if the first of them is raw HTML, so only
            // one of the same kind can stand in for it.
            let is_raw = |naming| naming == PlaceNaming::FileOfRaw;
            if place.file != file && is_raw(place.naming) == is_raw(naming) {
                place.repeated_in.insert(file.to_owned());
            }
            return;
        }
        let place = Place {
            file: file.to_owned(),
            naming,
            repeated_in: HashSet::new(),
        };
        places.insert(identifier.to_owned(), place);
    }

    fn add_section(&mut self, identifier: &str, file: &str) {
        if !self.sections.contains_key(identifier) {
            let place = Place {
                file: file.to_owned(),
                naming: PlaceNaming::File,
                repeated_in: HashSet::new(),
            };
            self.sections.insert(identifier.to_owned(), place);
        }
    }

    /// A Div with this class counts as a section, whatever it holds.
    fn add_div(&mut self, attr: &Attr, file: &str, inside: Inside) {
        let is_section = attr.classes.first().is_some_and(|class| class == "section");
        if is_section && inside != Inside::LeftOut {
            self.add_section(&attr.identifier, file);
        }
        self.add(&attr.identifier, file, PlaceNaming::File, inside);
    }

    fn add_flows(&mut self, flows: &[Flow<'_>], file: &str) {
        for flow in flows {
            match flow {
                Flow::Block(block) => {
                    self.add_blocks(std::slice::from_ref(*block), file, Inside::Text);
                }
                Flow::Heading(heading) => self.add_heading(heading, file),
                Flow::Section(section) => {
                    let identifier = section.identifier();
                    self.add_section(identifier, file);
                    self.add(identifier, file, PlaceNaming::File, Inside::Text);
                    self.add_heading(&section.heading, file);
                    self.add_flows(&section.children, file);
                }
                Flow::Div(attr, children) => {
                    self.add_div(attr, file, Inside::Text);
                    self.add_flows(children, file);
                }
                Flow::Empty | Flow::SectionEnd | Flow::SectionNotes(_) => {}
            }
        }
    }

    fn add_heading(&mut self, heading: &Heading<'_>, file: &str) {
        for identifier in [heading.identifier, &heading.attr.identifier] {
            self.add(identifier, file, PlaceNaming::File, Inside::Text);
        }
        self.add_inlines(heading.title, file, Inside::Text);
    }

    fn add_blocks(&mut self, blocks: &[Block], file: &str, inside: Inside) {
        for block in blocks {
            match block {
                Block::Plain(inlines) | Block::Para(inlines) => {
                    self.add_inlines(inlines, file, inside);
                }
                Block::Header(_, attr, title) => {
                    self.add(&attr.identifier, file, PlaceNaming::File, inside);
                    self.add_inlines(title, file, inside);
                }
                Block::LineBlock(lines) => {
                    for line in lines {
                        self.add_inlines(line, file, inside);
                    }
                }
                Block::BlockQuote(children) => self.add_blocks(children, file, inside),
                Block::Div(attr, children) => {
                    self.add_div(attr, file, inside);
                    self.add_blocks(children, file, inside);
                }
                Block::OrderedList(_, items) | Block::BulletList(items) => {
                    for item in items {
                        self.add_blocks(item, file, inside);
                    }
                }
                Block::DefinitionList(items) => {
                    for (term, definitions) in items {
                        self.add_inlines(term, file, inside);
                        for definition in definitions {
                            self.add_blocks(definition, file, inside);
                        }
                    }
                }
                Block::Figure(attr, caption, children) => {
                    self.add(&attr.identifier, file, PlaceNaming::OtherFile, inside);
                    self.add_blocks(&caption.long, file, inside);
                    self.add_blocks(children, file, inside);
                }
                Block::Table(table) => self.add_table(table, file, inside),
                Block::CodeBlock(attr, _) => {
                    self.add(&attr.identifier, file, PlaceNaming::OtherFile, inside);
                }
                Block::RawBlock(format, source) => self.add_raw(format, source, file, inside),
                Block::HorizontalRule => {}
            }
        }
    }

    fn add_table(&mut self, table: &Table, file: &str, inside: Inside) {
        self.add(&table.attr.identifier, file, PlaceNaming::File, inside);
        self.add_blocks(&table.caption.long, file, inside);
        let sections = [&table.head.attr, &table.foot.attr];
        let bodies = table.bodies.iter().map(|body| &body.attr);
        for attr in sections.into_iter().chain(bodies) {
            self.add(&attr.identifier, file, PlaceNaming::OtherFile, inside);
        }
        for row in crate::xml_doc::table_rows(table) {
            self.add(&row.attr.identifier, file, PlaceNaming::OtherFile, inside);
            for cell in &row.cells {
                let identifier = &cell.attr.identifier;
                self.add(identifier, file, PlaceNaming::OtherFile, inside);
                self.add_blocks(&cell.blocks, file, inside);
            }
        }
    }

    fn add_inlines(&mut self, inlines: &[Inline], file: &str, inside: Inside) {
        for inline in inlines {
            match inline {
                Inline::Note(blocks) => {
                    let inside = match inside {
                        Inside::Text => Inside::Note,
                        Inside::Note | Inside::LeftOut => Inside::LeftOut,
                    };
                    self.add_blocks(blocks, file, inside);
                }
                Inline::Emph(children)
                | Inline::Underline(children)
                | Inline::Strong(children)
                | Inline::Strikeout(children)
                | Inline::Superscript(children)
                | Inline::Subscript(children)
                | Inline::SmallCaps(children)
                | Inline::Quoted(_, children) => self.add_inlines(children, file, inside),
                Inline::Cite(citations, children) => {
                    for citation in citations {
                        self.add_inlines(&citation.prefix, file, inside);
                        self.add_inlines(&citation.suffix, file, inside);
                    }
                    self.add_inlines(children, file, inside);
                }
                Inline::Span(attr, children) | Inline::Link(attr, children, _) => {
                    self.add(&attr.identifier, file, PlaceNaming::File, inside);
                    self.add_inlines(children, file, inside);
                }
                Inline::Image(attr, children, _) => {
                    self.add(&attr.identifier, file, PlaceNaming::File, inside);
                    self.add_inlines(children, file, Inside::LeftOut);
                }
                Inline::Code(attr, _) => {
                    self.add(&attr.identifier, file, PlaceNaming::OtherFile, inside);
                }
                Inline::RawInline(format, source) => self.add_raw(format, source, file, inside),
                Inline::Str(_)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Math(..) => {}
            }
        }
    }

    fn add_raw(&mut self, format: &str, source: &str, file: &str, inside: Inside) {
        if format == "html" {
            for identifier in raw_html::identifiers(source) {
                self.add(&identifier, file, PlaceNaming::FileOfRaw, inside);
            }
        }
    }

    /// The file with the section of a navigation entry.
    pub(super) fn entry_file(&self, entry: &Entry) -> &str {
        self.sections
            .get(&entry.identifier)
            .map_or("", |place| place.file.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::FileIndex;
    use crate::html::{book::LinkTargets, flow::Flow};
    use folio_core::model::{Attr, Block, Inline};

    fn attr(identifier: String) -> Attr {
        let mut attr = Attr::empty();
        attr.identifier = identifier;
        attr
    }

    #[test]
    fn identifiers_repeated_in_many_files_take_linear_time() {
        let limit = std::time::Duration::from_secs(1);
        crate::linear_time::assert_linear("identifiers", 100_000, limit, |size| {
            let code = |identifier: String| Block::CodeBlock(attr(identifier), String::new());
            let blocks = (0..size)
                .map(|number| {
                    let span = Inline::Span(attr("b".into()), Vec::new());
                    let own = code(format!("c{number}"));
                    Block::Div(
                        attr("a".into()),
                        vec![code("x".into()), own, Block::Para(vec![span])],
                    )
                })
                .collect::<Vec<_>>();
            let files = (0..size)
                .map(|number| format!("{number}.html"))
                .collect::<Vec<_>>();
            let chapters = blocks
                .iter()
                .map(|block| [Flow::Block(block)])
                .collect::<Vec<_>>();
            let texts = chapters.iter().map(|chapter| chapter.as_slice());
            let index = FileIndex::new(texts.zip(files.iter().map(String::as_str)));
            assert_eq!(index.places["a"].file, "0.html");
            for page in &files {
                let targets = LinkTargets {
                    places: &index.places,
                    nearby: None,
                    page,
                    names_page: true,
                };
                // Every page has a block of code with this name itself.
                assert!(!targets.place("x").unwrap().1);
                assert!(targets.place("b").unwrap().1);
            }
        });
    }
}
