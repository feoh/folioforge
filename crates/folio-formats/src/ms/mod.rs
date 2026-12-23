//! A native, partial writer for the groff ms macro package.
//!
//! It emits fragment requests directly from the typed document tree. Pandoc is
//! used only by the conformance tests; no roff or PDF program is invoked here.
use crate::registry::{ArtifactSink, FormatError, FormatOptions, Writer};
use crate::roff::writer::{Dialect, Roff, inline_line};
use crate::tex_layout::Doc;
use folio_core::model::{Block, Document, Inline, MetaValue};
use folio_core::resource::ConversionContext;

pub struct MsWriter;

impl Writer for MsWriter {
    fn write(
        &self,
        document: &Document,
        options: &FormatOptions,
        _context: &mut ConversionContext,
        sink: &mut dyn ArtifactSink,
    ) -> Result<(), FormatError> {
        let mut output = String::new();
        if options.standalone {
            output.push_str(&title_page(document, options).render(None));
            output.push('\n');
        }
        output.push_str(&Roff::new(options, Dialect::Ms).render(&document.blocks)?);
        output.truncate(output.trim_end_matches('\n').len());
        output.push('\n');
        sink.write_main(output.as_bytes())
            .map_err(|error| FormatError::new("ms", format!("failed writing output: {error}")))
    }
}

fn title_page(document: &Document, options: &FormatOptions) -> Doc {
    let mut page = Doc::text(".EQ\ndelim @@\n.EN");
    let title = metadata_inlines(document, "title");
    if !title.is_empty() {
        page = page.above(".TL").above(inline_line(options, &title));
    }
    for author in metadata_author_values(document) {
        page = page.above(".AU").above(inline_line(options, &author));
    }
    let date = metadata_inlines(document, "date");
    if !date.is_empty() {
        page = page
            .above(".sp 0.5\n.ft R")
            .above(inline_line(options, &date));
    }
    page.above(".1C")
}

fn metadata_inlines(document: &Document, name: &str) -> Vec<Inline> {
    match document.metadata.get(name) {
        Some(MetaValue::Inlines(inlines)) => inlines.clone(),
        Some(MetaValue::String(text)) => vec![Inline::Str(text.clone())],
        Some(MetaValue::Blocks(blocks)) => blocks
            .iter()
            .flat_map(|block| match block {
                Block::Plain(inlines) | Block::Para(inlines) => inlines.clone(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn metadata_author_values(document: &Document) -> Vec<Vec<Inline>> {
    match document.metadata.get("author") {
        Some(MetaValue::List(authors)) => authors
            .iter()
            .filter_map(|author| match author {
                MetaValue::Inlines(inlines) => Some(inlines.clone()),
                MetaValue::String(text) => Some(vec![Inline::Str(text.clone())]),
                _ => None,
            })
            .collect(),
        Some(MetaValue::Inlines(inlines)) => vec![inlines.clone()],
        Some(MetaValue::String(text)) => vec![vec![Inline::Str(text.clone())]],
        _ => Vec::new(),
    }
}
