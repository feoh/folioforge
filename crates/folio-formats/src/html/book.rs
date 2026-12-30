//! What differs in HTML that is part of an EPUB book.

use super::attributes::output_identifier;
use super::markup::{Attributes, Markup};
use super::render::Renderer;
use folio_core::model::{Block, Inline};
use std::collections::HashMap;

/// The book a page belongs to.
#[derive(Clone, Copy)]
pub(crate) struct Book<'a> {
    /// The file that holds each identifier.
    pub files: &'a HashMap<String, String>,
    /// Whether notes are pop-ups, as in EPUB, or the same as in other pages.
    pub notes: BookNotes,
    /// Whether section numbers are only attributes.
    pub hides_section_numbers: bool,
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

    /// Whether attributes that only direct the writer are left out.
    pub(super) fn omits_directives(&self) -> bool {
        self.epub_notes() == Some(BookNotes::Epub2)
    }

    /// The address of an identifier that may be in another file of the book.
    pub(super) fn fragment_url(&self, fragment: &str) -> String {
        if let Some(file) = self.book.and_then(|book| book.files.get(fragment)) {
            let identifier = output_identifier(fragment, self.keeps_identifiers());
            return format!("{file}#{identifier}");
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
