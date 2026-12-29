//! Division of a document into chapters.

use super::{
    raw_html,
    walk::{self, Rewrite},
};
use crate::{
    html::{
        contents::Entry,
        flow::{Flow, Heading, Section},
        output_identifier,
    },
    latex::engine::children_of_mut,
    registry::FormatOptions,
    tiki::identifiers::{IdentifierOptions, IdentifierRegistry, inline_list_to_identifier},
    xml_doc::walk_blocks,
};
use folio_core::model::{Attr, Block, Inline};
use std::collections::HashMap;

/// Give every section an identifier, and all identifiers the form that XML
/// requires. A heading leaves it to the Div that only holds its section. The
/// writer's extensions tell how an identifier is made from a title.
pub(super) fn identify_sections(blocks: &mut [Block], options: &FormatOptions) {
    walk::blocks(blocks, &mut XmlIdentifiers);
    let mut used = IdentifierRegistry::default();
    reserve_given(blocks, &mut used);
    let options = IdentifierOptions {
        auto: true,
        gfm: options.has_extension("gfm_auto_identifiers", false),
        ascii: options.has_extension("ascii_identifiers", false),
    };
    identify(blocks, &mut used, options, false);
    // Pandoc counts these apart, so it can write an identifier twice in a file.
    let mut enclosed = Vec::new();
    collect_enclosed(blocks, false, &mut enclosed);
    for (_, attr, title) in enclosed {
        attr.identifier = used.register(options, title);
    }
}

/// A heading level, and what the identifier of its section goes to and is
/// made from.
type Unidentified<'a> = (i64, &'a mut Attr, &'a [Inline]);

/// Find the Divs without an identifier that claim to be a section, inner ones
/// first. Only those inside other blocks count, such as quotes and lists.
fn collect_enclosed<'a>(
    blocks: &'a mut [Block],
    is_enclosed: bool,
    sections: &mut Vec<Unidentified<'a>>,
) {
    for block in blocks {
        match block {
            Block::Div(attr, children) => {
                let claims_section = is_enclosed
                    && attr.identifier.is_empty()
                    && attr.classes.first().is_some_and(|class| class == "section")
                    && matches!(children.first(), Some(Block::Header(..)));
                if !claims_section {
                    collect_enclosed(children, is_enclosed, sections);
                } else if let Some((Block::Header(_, _, title), rest)) = children.split_first_mut()
                {
                    collect_enclosed(rest, is_enclosed, sections);
                    // It ends before anything that follows it.
                    sections.push((i64::MAX, attr, title));
                }
            }
            Block::BlockQuote(children) => collect_enclosed(children, true, sections),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    collect_enclosed(item, true, sections);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    collect_in_notes(term, sections);
                    for definition in definitions {
                        collect_enclosed(definition, true, sections);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                collect_enclosed(&mut caption.long, true, sections);
                collect_enclosed(content, true, sections);
            }
            Block::Table(table) => {
                collect_enclosed(&mut table.caption.long, true, sections);
                let bodies = table.bodies.iter_mut().flat_map(|body| {
                    body.intermediate_head
                        .iter_mut()
                        .chain(body.body_rows.iter_mut())
                });
                let rows = table.head.rows.iter_mut().chain(bodies);
                for row in rows.chain(table.foot.rows.iter_mut()) {
                    for cell in &mut row.cells {
                        collect_enclosed(&mut cell.blocks, true, sections);
                    }
                }
            }
            Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
                collect_in_notes(content, sections);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    collect_in_notes(line, sections);
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn collect_in_notes<'a>(inlines: &'a mut [Inline], sections: &mut Vec<Unidentified<'a>>) {
    for inline in inlines {
        if let Inline::Note(blocks) = inline {
            collect_enclosed(blocks, true, sections);
        } else if let Some(children) = children_of_mut(inline) {
            collect_in_notes(children, sections);
        }
    }
}

fn reserve_given(blocks: &[Block], used: &mut IdentifierRegistry) {
    for block in blocks {
        match block {
            Block::Header(_, attr, _) => used.reserve(&attr.identifier),
            Block::Div(attr, children) => {
                if is_single_section(children) {
                    used.reserve(&attr.identifier);
                }
                reserve_given(children, used);
            }
            _ => {}
        }
    }
}

fn identify(
    blocks: &mut [Block],
    used: &mut IdentifierRegistry,
    options: IdentifierOptions,
    first_is_identified: bool,
) {
    for (index, block) in blocks.iter_mut().enumerate() {
        match block {
            Block::Header(_, attr, title)
                if attr.identifier.is_empty() && (index > 0 || !first_is_identified) =>
            {
                // Pandoc leaves a made identifier as it is, even when
                // GitHub's style starts it with a digit or a hyphen.
                attr.identifier = used.register(options, title);
            }
            Block::Div(attr, children) => {
                let becomes_section = !attr.identifier.is_empty() && is_single_section(children);
                identify(children, used, options, becomes_section);
            }
            _ => {}
        }
    }
}

/// Like [`identify_sections`] for pages that are not XML, where subsections
/// are named before the sections around them.
pub(super) fn identify_inner_sections_first(blocks: &mut [Block]) {
    let mut sections = Vec::new();
    let mut used = IdentifierRegistry::default();
    collect_unidentified(blocks, &mut used, false, &mut sections);
    // A section ends before the next one that is not deeper.
    let mut open: Vec<Unidentified<'_>> = Vec::new();
    let mut close = |open: &mut Vec<Unidentified<'_>>, level: i64| {
        while open.last().is_some_and(|(last, ..)| *last >= level) {
            if let Some((_, attr, title)) = open.pop()
                && attr.identifier.is_empty()
            {
                let options = IdentifierOptions {
                    auto: true,
                    ..IdentifierOptions::default()
                };
                attr.identifier = used.register(options, title);
            }
        }
    };
    for (level, attr, title) in sections {
        close(&mut open, level);
        open.push((level, attr, title));
    }
    close(&mut open, i64::MIN);
}

fn collect_unidentified<'a>(
    blocks: &'a mut [Block],
    used: &mut IdentifierRegistry,
    first_is_identified: bool,
    sections: &mut Vec<Unidentified<'a>>,
) {
    for (index, block) in blocks.iter_mut().enumerate() {
        match block {
            Block::Header(level, attr, title) => {
                if !attr.identifier.is_empty() {
                    used.reserve(&attr.identifier);
                }
                if index > 0 || !first_is_identified {
                    sections.push((*level, attr, title));
                }
            }
            Block::Div(attr, children) => {
                let becomes_section = !attr.identifier.is_empty() && is_single_section(children);
                collect_unidentified(children, used, becomes_section, sections);
            }
            _ => collect_enclosed(std::slice::from_mut(block), false, sections),
        }
    }
}

fn is_single_section(blocks: &[Block]) -> bool {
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
        super::html4::visit_block_attributes(block, &mut fix_identifier);
    }

    fn inline(&mut self, inline: &mut Inline) {
        super::html4::visit_inline_attributes(inline, &mut fix_identifier);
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

/// The file that holds each identifier. The first one counts.
#[derive(Default)]
pub(super) struct FileIndex {
    pub files: HashMap<String, String>,
    /// The same for sections alone, which may share identifiers with others.
    pub sections: HashMap<String, String>,
}

impl FileIndex {
    fn add(&mut self, identifier: &str, file: &str) {
        if !identifier.is_empty() && !self.files.contains_key(identifier) {
            self.files.insert(identifier.to_owned(), file.to_owned());
        }
    }

    pub(super) fn add_chapter(&mut self, flows: &[Flow<'_>], file: &str) {
        for flow in flows {
            match flow {
                Flow::Block(block) => block_identifiers(std::slice::from_ref(*block), &mut |id| {
                    self.add(id, file);
                }),
                Flow::Heading(heading) => self.add_heading(heading, file),
                Flow::Section(section) => {
                    let identifier = section.identifier();
                    self.sections
                        .entry(identifier.to_owned())
                        .or_insert_with(|| file.to_owned());
                    self.add(identifier, file);
                    self.add_heading(&section.heading, file);
                    self.add_chapter(&section.children, file);
                }
                Flow::Div(attr, children) => {
                    self.add(&attr.identifier, file);
                    self.add_chapter(children, file);
                }
                Flow::Empty | Flow::SectionEnd => {}
            }
        }
    }

    /// The file with the section of a navigation entry.
    pub(super) fn entry_file(&self, entry: &Entry) -> &str {
        self.sections
            .get(&entry.identifier)
            .map_or("", String::as_str)
    }

    fn add_heading(&mut self, heading: &Heading<'_>, file: &str) {
        self.add(heading.identifier, file);
        self.add(&heading.attr.identifier, file);
        block_identifiers(&[Block::Plain(heading.title.to_vec())], &mut |id| {
            self.add(id, file);
        });
    }
}

/// Identifiers that links can lead to. Those of code and figures are not
/// among them in Pandoc either.
fn block_identifiers(blocks: &[Block], add: &mut dyn FnMut(&str)) {
    let add = std::cell::RefCell::new(add);
    let raw = |format: &str, source: &str| {
        if format == "html" {
            for identifier in raw_html::identifiers(source) {
                add.borrow_mut()(&identifier);
            }
        }
    };
    walk_blocks(
        blocks,
        &mut |block| match block {
            Block::Header(_, attr, _) | Block::Div(attr, _) => {
                add.borrow_mut()(&attr.identifier);
            }
            Block::Table(table) => add.borrow_mut()(&table.attr.identifier),
            Block::RawBlock(format, source) => raw(format, source),
            _ => {}
        },
        &mut |inline| match inline {
            Inline::Span(attr, _) | Inline::Link(attr, _, _) | Inline::Image(attr, _, _) => {
                add.borrow_mut()(&attr.identifier);
            }
            Inline::RawInline(format, source) => raw(format, source),
            _ => {}
        },
    );
}
