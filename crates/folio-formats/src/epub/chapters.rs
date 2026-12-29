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
    registry::FormatOptions,
    tiki::identifiers::{IdentifierOptions, IdentifierRegistry, inline_list_to_identifier},
    xml_doc::walk_blocks,
};
use folio_core::model::{Attr, Block, Inline};
use std::collections::{HashMap, HashSet};

/// Give every section an identifier, and all identifiers the form that XML
/// requires. The writer's extensions tell how an identifier is made from the
/// title of a heading that is in no other block. These headings come first.
pub(super) fn identify_sections(blocks: &mut [Block], options: &FormatOptions) {
    walk::blocks(blocks, &mut XmlIdentifiers);
    let mut used = IdentifierRegistry::default();
    for block in blocks.iter() {
        if let Block::Header(_, attr, _) = block {
            used.reserve(&attr.identifier);
        }
    }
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
            Block::Div(attr, children) if is_single_section(children) => &attr.identifier,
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
                let becomes_section = !attr.identifier.is_empty() && is_single_section(children);
                identify(children, names, becomes_section);
                if becomes_section {
                    names.used.reserve(&attr.identifier);
                }
            }
            other => walk::blocks(std::slice::from_mut(other), names),
        }
    }
    names.close(&mut open, i64::MIN);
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
                Flow::Block(block) => {
                    let block = std::slice::from_ref(*block);
                    self.add_inner_sections(block, file);
                    block_identifiers(block, &mut |id| self.add(id, file));
                }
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

    /// Add the sections inside lists, quotations, notes and the like.
    fn add_inner_sections(&mut self, blocks: &[Block], file: &str) {
        crate::xml_doc::visit_blocks(blocks, &mut |block| {
            if let Some((attr, ..)) = crate::xml_doc::section_parts(block) {
                self.sections
                    .entry(attr.identifier.clone())
                    .or_insert_with(|| file.to_owned());
            }
        });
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
        let title = [Block::Plain(heading.title.to_vec())];
        self.add_inner_sections(&title, file);
        block_identifiers(&title, &mut |id| self.add(id, file));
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
