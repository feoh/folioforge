//! OPML outline reader and writer, following the Pandoc OPML 2.0 mapping.
//!
//! The text of an outline is HTML and its note is Markdown.
#[path = "opml_writer.rs"]
mod writer;

use crate::extensions::Extensions;
use crate::html::HtmlReader;
use crate::markdown::{MarkdownOptions, parse as parse_markdown};
use crate::registry::{ExtensionOverride, FormatError, FormatOptions, Reader};
use crate::tab_options::normalize_source;
use crate::xml_tree::{Content, Element, MAX_XML_BYTES, parse, words};
use folio_core::model::{Attr, Block, Document, Inline, MetaValue, Target};
use folio_core::resource::ConversionContext;
use std::collections::BTreeMap;
pub use writer::OpmlWriter;

const FORMAT: &str = "opml";
/// Extensions of the notes that also apply to the HTML in titles.
const TITLE_EXTENSIONS: [&str; 7] = [
    "smart",
    "raw_html",
    "tex_math_dollars",
    "tex_math_single_backslash",
    "tex_math_double_backslash",
    "native_divs",
    "native_spans",
];

/// Words in notes that a non-breaking space follows: fewer than in Markdown.
const NOTE_ABBREVIATIONS: [&str; 28] = [
    "Capt.", "Dr.", "Gen.", "Gov.", "Hon.", "M.A.", "M.D.", "Mr.", "Mrs.", "Ms.", "Ph.D.", "Pres.",
    "Prof.", "Rep.", "Rev.", "Sen.", "Sgt.", "St.", "cf.", "ch.", "cp.", "e.g.", "i.e.", "p.",
    "pp.", "sec.", "vol.", "vs.",
];

pub struct OpmlReader;

impl Reader for OpmlReader {
    fn read(
        &self,
        source: &[u8],
        options: &FormatOptions,
        context: &mut ConversionContext,
    ) -> Result<Document, FormatError> {
        let source = std::str::from_utf8(source)
            .map_err(|e| fail(format!("input is not valid UTF-8: {e}")))?;
        let source = normalize_source(
            source,
            options.tab_stop.unwrap_or(4),
            options.preserve_tabs,
            FORMAT,
            MAX_XML_BYTES,
        )
        .map_err(fail)?;
        let content = parse(&source, context.validation_limits()).map_err(fail)?;
        let mut note_options = MarkdownOptions::for_format("markdown")
            .and_then(|markdown| markdown.apply_overrides(&options.extensions))
            .map_err(|e| fail(e.to_string()))?;
        // `--columns` does not reach notes; their tables are measured for 80.
        note_options.columns = 80;
        note_options.reading.abbreviations = Some(NOTE_ABBREVIATIONS.map(str::to_owned).into());
        if let Some(tab_stop) = options.tab_stop {
            note_options.tab_stop = tab_stop;
        }
        let title_options = FormatOptions {
            extensions: TITLE_EXTENSIONS
                .iter()
                .map(|name| ExtensionOverride {
                    name: (*name).to_owned(),
                    enabled: note_options.extension_enabled(name),
                })
                .collect(),
            ..options.clone()
        };
        let mut outlines = Outlines {
            context,
            note_options,
            title_options,
            document: Document::empty(),
        };
        outlines.document.api_version = vec![1, 23, 1, 2];
        outlines.document.metadata = BTreeMap::from([
            ("author".to_owned(), MetaValue::List(Vec::new())),
            ("date".to_owned(), MetaValue::Inlines(Vec::new())),
            ("title".to_owned(), MetaValue::Inlines(Vec::new())),
        ]);
        outlines.read(&content, 1)?;
        let mut document = outlines.document;
        crate::md::media::resolve_embedded_images(&mut document, context, FORMAT)?;
        Ok(document)
    }
}

fn fail(message: impl Into<String>) -> FormatError {
    FormatError::new(FORMAT, message)
}

struct Outlines<'c> {
    context: &'c mut ConversionContext,
    note_options: MarkdownOptions,
    title_options: FormatOptions,
    document: Document,
}

impl Outlines<'_> {
    fn read(&mut self, content: &[Content], level: i64) -> Result<(), FormatError> {
        for child in content {
            let Content::Element(element) = child else {
                continue;
            };
            match element.name.as_str() {
                "ownerName" => {
                    let name = MetaValue::Inlines(words(&element.own_text()));
                    self.set("author", MetaValue::List(vec![name]));
                }
                "dateModified" => {
                    self.set("date", MetaValue::Inlines(words(&element.own_text())));
                }
                "title" => self.set("title", MetaValue::Inlines(words(&element.own_text()))),
                "outline" => {
                    let title = self.title(element)?;
                    let blocks = &mut self.document.blocks;
                    blocks.push(Block::Header(level, Attr::empty(), title));
                    let note = element.value("_note");
                    if !note.trim().is_empty() {
                        let parsed = parse_markdown(note, &self.note_options)
                            .map_err(|e| fail(e.to_string()))?;
                        blocks.extend(parsed.document.blocks);
                    }
                    self.read(&element.children, level + 1)?;
                }
                _ => self.read(&element.children, level)?,
            }
        }
        Ok(())
    }

    fn set(&mut self, field: &str, value: MetaValue) {
        self.document.metadata.insert(field.to_owned(), value);
    }

    fn title(&mut self, element: &Element) -> Result<Vec<Inline>, FormatError> {
        let text = element.value("text");
        let title = if text.contains(|character: char| !character.is_alphanumeric()) {
            let mut extensions = Extensions::of_reader("html", &self.title_options)?;
            if self.note_options.extension_enabled("old_dashes") {
                extensions = extensions.with("old_dashes");
            }
            let title = HtmlReader
                .read_with(
                    text.as_bytes(),
                    &self.title_options,
                    extensions,
                    self.context,
                )
                .map_err(|e| fail(e.message))?;
            crate::xml_doc::blocks_to_inlines(&title.blocks)
        } else {
            words(text)
        };
        if element.value("type").eq_ignore_ascii_case("link") {
            let target = Target {
                url: element.value("url").to_owned(),
                title: String::new(),
            };
            return Ok(vec![Inline::Link(Attr::empty(), title, target)]);
        }
        Ok(title)
    }
}
