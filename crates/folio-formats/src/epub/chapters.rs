//! Division of a document into chapters.

use super::raw_html;
use crate::{
    html::flow::{Flow, Heading, Section},
    tiki::identifiers::{IdentifierOptions, IdentifierRegistry, inline_list_to_identifier},
    xml_doc::walk_blocks,
};
use folio_core::model::{Attr, Block, Inline};
use std::collections::HashMap;

/// One entry of the navigation.
pub(super) struct Entry {
    pub identifier: String,
    pub title: Vec<Inline>,
    pub number: Option<String>,
    pub level: i64,
    pub children: Vec<Entry>,
}

/// Give every heading an identifier.
pub(super) fn identify_headings(blocks: &mut [Block]) {
    fn identify(blocks: &mut [Block], used: &mut IdentifierRegistry) {
        for block in blocks {
            match block {
                Block::Header(_, attr, title) if attr.identifier.is_empty() => {
                    attr.identifier = used.register(
                        IdentifierOptions {
                            auto: true,
                            ..IdentifierOptions::default()
                        },
                        title,
                    );
                }
                Block::Header(_, attr, _) => used.reserve(&attr.identifier),
                Block::Div(_, children) => identify(children, used),
                _ => {}
            }
        }
    }
    identify(blocks, &mut IdentifierRegistry::default());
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
    attr.identifier = inline_list_to_identifier(IdentifierOptions::default(), &title);
    if attr.identifier.is_empty() {
        attr.identifier = "section".into();
    }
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

fn section_identifier<'a>(section: &Section<'a>) -> &'a str {
    match section.div {
        Some(div) if !div.identifier.is_empty() => &div.identifier,
        _ => section.heading.identifier,
    }
}

/// Outline of the sections. Those marked as unlisted are only part of it when
/// they are numbered.
pub(super) fn outline(flows: &[Flow<'_>]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for flow in flows {
        let mut flow = flow;
        while let Flow::Div(_, children) = flow
            && let [child @ (Flow::Div(..) | Flow::Section(_))] = children.as_slice()
        {
            flow = child;
        }
        let Flow::Section(section) = flow else {
            continue;
        };
        let classes = &section.heading.attr.classes;
        if section.heading.number.is_none() && classes.iter().any(|class| class == "unlisted") {
            continue;
        }
        entries.push(Entry {
            identifier: section_identifier(section).to_owned(),
            title: section.heading.title.to_vec(),
            number: section.heading.number.clone(),
            level: section.heading.level,
            children: outline(&section.children),
        });
    }
    entries
}

/// The file that holds each identifier. The first one counts.
#[derive(Default)]
pub(super) struct FileIndex {
    pub files: HashMap<String, String>,
    /// The same for sections alone, which may share identifiers with others.
    sections: HashMap<String, String>,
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
                    let identifier = section_identifier(section);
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
