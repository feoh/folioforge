//! What differs in HTML that is part of an EPUB book.

use super::attributes::output_identifier;
use super::markup::{Attributes, Markup};
use super::render::Renderer;
use folio_core::model::{Block, Inline};
use std::collections::{HashMap, HashSet};

/// The book a page belongs to.
#[derive(Clone, Copy)]
pub(crate) struct Book {
    /// Whether notes are pop-ups, as in EPUB, or the same as in other pages.
    pub notes: BookNotes,
    /// Whether section numbers are only attributes.
    pub hides_section_numbers: bool,
}

/// Where an identifier stands in a book of several files.
pub(crate) struct Place {
    pub file: String,
    pub naming: PlaceNaming,
    /// Later files that have the identifier too. Only known for names that
    /// links on the same page do not look up.
    pub repeated_in: HashSet<String>,
}

/// How a link names an identifier in a book.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum PlaceNaming {
    /// With the file, also on the same page.
    File,
    /// With the file, but without the identifier prefix, which raw HTML does
    /// not get.
    FileOfRaw,
    /// With the file only on other pages. Pandoc never names it, so that its
    /// links from other pages lead nowhere.
    OtherFile,
    /// With the file, but without the prefix. No page shows the identifier, so
    /// that no link to it can work.
    LeftOut,
}

/// The targets of the links on one page.
#[derive(Clone, Copy)]
pub(crate) struct LinkTargets<'a> {
    pub places: &'a HashMap<String, Place>,
    /// Identifiers in the metadata or title around the links. They are on the
    /// same page.
    pub nearby: Option<&'a HashMap<String, Place>>,
    /// The file with the links, or nothing where links always name a file.
    pub page: &'a str,
    /// Whether links name this file too, as they do in the text of a book.
    pub names_page: bool,
}

impl LinkTargets<'_> {
    /// The place of an identifier, and whether a link has to name its file.
    pub fn place(&self, identifier: &str) -> Option<(&Place, bool)> {
        if let Some(place) = self.nearby.and_then(|nearby| nearby.get(identifier)) {
            return Some((place, false));
        }
        let place = self.places.get(identifier)?;
        let is_here = place.file == self.page;
        let names_file = match place.naming {
            PlaceNaming::LeftOut if !self.names_page => return None,
            PlaceNaming::LeftOut => true,
            PlaceNaming::OtherFile => !is_here && !place.repeated_in.contains(self.page),
            PlaceNaming::File | PlaceNaming::FileOfRaw => self.names_page || !is_here,
        };
        Some((place, names_file))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum BookNotes {
    Epub2,
    Epub3,
    Web,
}

impl Renderer<'_> {
    /// The notes of an EPUB book, unless this page has ordinary ones.
    pub(super) fn epub_notes(&self) -> Option<BookNotes> {
        self.book
            .map(|book| book.notes)
            .filter(|notes| *notes != BookNotes::Web)
    }

    /// The address of an identifier that may be in another file of the book.
    pub(super) fn fragment_url(&self, fragment: &str) -> String {
        let targets = self.link_targets.as_ref();
        if let Some((place, names_file)) = targets.and_then(|targets| targets.place(fragment)) {
            // Pandoc forgets the prefix in links that name a file, so that none
            // of them finds its target.
            let prefix = match place.naming {
                PlaceNaming::FileOfRaw | PlaceNaming::LeftOut => "",
                PlaceNaming::File | PlaceNaming::OtherFile => &self.identifier_prefix,
            };
            let file = if names_file { &place.file } else { "" };
            let identifier = output_identifier(fragment, self.keeps_identifiers());
            return format!("{file}#{prefix}{identifier}");
        }
        // The reference forgets the identifier prefix in reveal.js.
        match self.fragment_prefix() {
            "" => format!("#{}", self.naming().identifier(fragment)),
            prefix => format!(
                "#{prefix}{}",
                output_identifier(fragment, self.keeps_identifiers())
            ),
        }
    }

    pub(super) fn needs_alternative_text(&self) -> bool {
        self.epub_notes().is_some() || matches!(self.format, "epub2" | "epub3")
    }

    /// Render the reference to a note and return the note itself, or nothing
    /// when this is not an EPUB book.
    pub(super) fn epub_note(
        &mut self,
        number: usize,
        blocks: &[Block],
        out: &mut Markup,
    ) -> Option<Markup> {
        let notes = self.epub_notes()?;
        let reference = self.generated_identifier(format_args!("fnref{number}"));
        let mut content = Markup::default();
        if notes == BookNotes::Epub2 {
            let is_plain = matches!(blocks.first(), Some(Block::Plain(_)));
            if !is_plain {
                content.open("p", &[]);
            }
            content.open(
                "a",
                &[
                    ("href".into(), format!("#{reference}")),
                    ("class".into(), "footnote-back".into()),
                ],
            );
            content.raw(&number.to_string());
            content.close("a");
            content.raw(".");
            let (first, rest) = match blocks.split_first() {
                Some((Block::Para(inlines) | Block::Plain(inlines), rest)) => {
                    (inlines.as_slice(), rest)
                }
                _ => (&[] as &[Inline], blocks),
            };
            if !first.is_empty() {
                content.space();
                self.inlines(first, &mut content);
            }
            if !is_plain {
                content.close("p");
            }
            // Raw text of another format leaves nothing, also no empty line.
            if rest.iter().any(|block| !self.is_omitted(block)) {
                content.newline();
                self.blocks(rest, &mut content);
            }
        } else {
            self.blocks(blocks, &mut content);
        }
        let mut attributes: Attributes = vec![
            (
                "href".into(),
                format!("#{}", self.generated_identifier(format_args!("fn{number}"))),
            ),
            ("class".into(), "footnote-ref".into()),
            ("id".into(), reference),
        ];
        if notes == BookNotes::Epub3 {
            attributes.push(("epub:type".into(), "noteref".into()));
            attributes.push(("role".into(), "doc-noteref".into()));
        }
        out.open("a", &attributes);
        out.text(&number.to_string());
        out.close("a");
        Some(content)
    }

    /// Render the collected notes of an EPUB page. Returns whether it is one.
    pub(super) fn epub_footnotes(
        &mut self,
        start: usize,
        notes: &mut Vec<Markup>,
        out: &mut Markup,
    ) -> bool {
        let Some(kind) = self.epub_notes() else {
            return false;
        };
        let (class, identifier) = self.note_place();
        let class = ("class".into(), class.into());
        let epub3 = kind == BookNotes::Epub3;
        let (section, note) = if epub3 {
            ("section", "aside")
        } else {
            ("div", "div")
        };
        if epub3 {
            out.open(
                section,
                &[
                    ("id".into(), identifier),
                    class,
                    ("epub:type".into(), "footnotes".into()),
                ],
            );
        } else {
            out.open(section, &[class]);
        }
        if !self.has_notes_after_blocks() {
            out.newline();
            out.void("hr", &[]);
        }
        for (index, content) in std::mem::take(notes).into_iter().enumerate() {
            let mut attributes = Attributes::new();
            if epub3 {
                attributes.push(("epub:type".into(), "footnote".into()));
                attributes.push(("role".into(), "doc-footnote".into()));
            }
            attributes.push((
                "id".into(),
                self.generated_identifier(format_args!("fn{}", start + index)),
            ));
            out.newline();
            out.open(note, &attributes);
            out.newline();
            out.append(content);
            out.newline();
            out.close(note);
        }
        out.newline();
        out.close(section);
        true
    }
}
