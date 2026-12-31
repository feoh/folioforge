//! The pages of a book.

use super::metadata::Version;
use crate::html::{
    RepeatedAttributes,
    book::{Book, BookNotes, LinkTargets, Place},
    contents,
    flow::Flow,
    markup::Markup,
    page::define_variables,
    render::Renderer,
};
use crate::layout::{Doc, text};
use crate::registry::{FormatError, FormatOptions};
use crate::template::{self, Template, TemplateContext, TemplateValue};
use crate::writer::WrapMode;
use folio_core::model::{Document, Inline, MetaValue};
use std::collections::HashMap;

/// What all pages of a book have in common.
pub(super) struct PageStyle<'a> {
    pub version: Version,
    pub language: &'a str,
    /// Paths below the directory of the package document.
    pub stylesheets: &'a [String],
    /// The options without metadata, which the book already contains.
    pub options: &'a FormatOptions,
    pub repeated: &'a RepeatedAttributes,
    pub template: Template,
    /// For links from one file of the book to another.
    pub places: &'a HashMap<String, Place>,
    /// The identifiers in the metadata, which the front matter shows.
    pub in_metadata: &'a HashMap<String, Place>,
    /// Names a page without a title.
    pub source_name: &'a str,
}

/// A page whose metadata has been rendered but whose body has not.
pub(super) struct Page<'a> {
    pub renderer: Renderer<'a>,
    metadata: Document,
    variables: TemplateContext,
}

impl<'a> PageStyle<'a> {
    pub(super) fn renderer(&self) -> Renderer<'a> {
        let html5 = self.version == Version::Epub3;
        let format = if html5 { "epub3" } else { "epub2" };
        Renderer::new(format, html5, None, self.options, self.repeated)
    }

    pub(super) fn inlines(&self, inlines: &[Inline]) -> String {
        let mut out = Markup::default();
        self.renderer().inlines(inlines, &mut out);
        out.render(WrapMode::None, 0)
    }

    /// Like [`Self::inlines`], with the line feeds that end the text.
    pub(super) fn inlines_with_last_line_feeds(&self, inlines: &[Inline]) -> String {
        let mut out = Markup::default();
        self.renderer().inlines(inlines, &mut out);
        out.render_with_last_line_feeds(WrapMode::None, 0)
    }

    /// Start a page that shows the metadata of the book.
    pub(super) fn page(
        &self,
        document: &Document,
        root: &str,
        file: &'a str,
    ) -> Result<Page<'a>, FormatError> {
        let metadata = Document {
            metadata: document.metadata.clone(),
            ..Document::empty()
        };
        let targets = LinkTargets {
            places: self.places,
            nearby: Some(self.in_metadata),
            page: file,
            names_page: false,
        };
        self.start(metadata, root, targets)
    }

    /// Start a page that has only a title.
    pub(super) fn titled_page(
        &self,
        title: Vec<Inline>,
        root: &str,
        file: &'a str,
    ) -> Result<Page<'a>, FormatError> {
        let mut metadata = Document::empty();
        metadata
            .metadata
            .insert("title".into(), MetaValue::Inlines(title));
        let targets = LinkTargets {
            places: self.places,
            nearby: None,
            page: file,
            names_page: true,
        };
        self.start(metadata, root, targets)
    }

    fn start(
        &self,
        metadata: Document,
        root: &str,
        targets: LinkTargets<'a>,
    ) -> Result<Page<'a>, FormatError> {
        let mut renderer = self.renderer();
        renderer.book = Some(Book {
            notes: match self.version {
                Version::Epub2 => BookNotes::Epub2,
                Version::Epub3 => BookNotes::Epub3,
            },
            hides_section_numbers: false,
        });
        renderer.link_targets = Some(targets);
        let mut variables = template::context(&metadata, self.options, &mut renderer)?;
        variables.insert("lang", self.language);
        variables.insert(
            "css",
            self.stylesheets
                .iter()
                .map(|path| format!("{root}{path}"))
                .collect::<Vec<_>>(),
        );
        Ok(Page {
            renderer,
            metadata,
            variables,
        })
    }

    pub(super) fn finish(&self, page: Page<'_>, body: Doc) -> Result<String, FormatError> {
        let mut variables = page.variables;
        // The stylesheets of the book take care of everything.
        variables.define("document-css", false);
        define_variables(
            &mut variables,
            &page.metadata,
            &page.renderer,
            self.source_name,
        );
        variables.define("body", body);
        self.template
            .render(variables)
            .map(|page| page.render(None))
            .map_err(|error| FormatError::new(page.renderer.format, error.to_string()))
    }

    /// Finish a page without content of its own. It still shows the notes in
    /// its metadata.
    pub(super) fn finish_front(&self, mut page: Page<'_>) -> Result<String, FormatError> {
        let mut out = Markup::default();
        page.renderer.append_footnotes(&mut out);
        self.finish(page, out.into_doc(WrapMode::Auto))
    }

    pub(super) fn finish_chapter(
        &self,
        mut page: Page<'a>,
        chapter: &[Flow<'a>],
    ) -> Result<String, FormatError> {
        let mut out = Markup::default();
        let ((), body) = self.repeated.during(|| {
            page.renderer.flows(chapter, &mut out);
            page.renderer.append_footnotes(&mut out);
        });
        if self.options.table_of_contents {
            // Links within the page do not name its file.
            page.renderer.book = None;
            page.renderer.link_targets = None;
            let outline = contents::outline(chapter);
            if let Some(contents) = contents::render(&mut page.renderer, &outline) {
                let contents = contents.into_doc(WrapMode::Auto);
                page.set("toc", contents.clone());
                page.set("table-of-contents", contents);
            }
            // Pandoc makes the contents first.
            self.repeated.move_to_end(body);
        }
        self.finish(page, out.into_doc(WrapMode::Auto))
    }

    pub(super) fn finish_navigation(
        &self,
        page: Page<'_>,
        body: &str,
    ) -> Result<String, FormatError> {
        self.finish(page, text(body))
    }
}

impl Page<'_> {
    /// Set a variable whatever the document or the user say.
    pub(super) fn set(&mut self, name: &str, value: impl Into<TemplateValue>) {
        self.variables.insert(name, value);
    }
}
