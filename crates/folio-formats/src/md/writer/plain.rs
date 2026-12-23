//! Plain text: the parts of its output that surround the body.
use super::{MarkdownWriter, Renderer, Variant};
use crate::layout::{Doc, Node, cat, cr};
use crate::markdown::MarkdownOptions;
use crate::registry::{BlockPosition, FormatError, FormatOptions};
use crate::template::{self, TemplateContext};
use crate::writer::WrapMode;
use folio_core::model::{Block, Document, Inline};
use folio_core::resource::ConversionContext;

const WRITER: MarkdownWriter = MarkdownWriter {
    format: "plain",
    variant: Variant::Plain,
};

fn extensions(options: &FormatOptions) -> Result<MarkdownOptions, FormatError> {
    MarkdownOptions::for_writer_format(WRITER.format)
        .and_then(|extensions| extensions.apply_overrides(&options.extensions))
        .map_err(|failure| FormatError::new(WRITER.format, failure.to_string()))
}

/// A document as plain text.
pub(crate) fn render(
    document: &Document,
    options: &FormatOptions,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let mut renderer = Renderer::new(&WRITER, options, extensions(options)?, context);
    // The notes of the metadata are written even if the rest is not.
    let metadata = template::metadata_context(document, options, &mut renderer)?;
    // The contents can take notes and link labels even if nothing prints them.
    let contents = options
        .table_of_contents
        .then(|| renderer.table_of_contents(document))
        .transpose()?;
    let mut variables = None;
    if template::is_wanted(options) {
        let title_block = title_block(&metadata);
        let variables = variables.insert(template::with_user_variables(metadata, options)?);
        if !document.metadata.is_empty() {
            variables.define("titleblock", title_block);
        }
        if let Some(contents) = contents {
            variables.define("toc", contents.clone());
            variables.define("table-of-contents", contents);
        }
    }
    let position = options.markup.reference_location;
    let metadata_has_notes = renderer.has_pending();
    let blocks = renderer.without_bibliography(&document.blocks);
    let mut body = renderer.blocks_and_notes(blocks)?;
    if renderer.ends_with_links && position == BlockPosition::Document {
        body = body.chomp();
    }
    // Notes of the metadata before the first heading start a paragraph.
    let starts_with_notes = position == BlockPosition::Section
        && metadata_has_notes
        && matches!(blocks.first(), Some(Block::Header(..)));
    if !starts_with_notes || variables.is_none() {
        body = match body.nodes().first() {
            Some(Node::Blank(count)) if *count > 1 => body,
            _ => body.nestle(),
        };
    }
    template::finish(WRITER.format, options, variables, body)
}

/// Inlines as plain text, where only line ends of the source may be kept.
pub(crate) fn inline_text(
    inlines: &[Inline],
    wrap: WrapMode,
    context: &mut ConversionContext,
) -> Result<String, FormatError> {
    let options = FormatOptions {
        wrap,
        ..FormatOptions::default()
    };
    let mut renderer = Renderer::new(&WRITER, &options, extensions(&options)?, context);
    Ok(renderer.inlines(inlines)?.render(None))
}

/// The title, the authors and the date on lines of their own.
fn title_block(variables: &TemplateContext) -> Doc {
    let mut authors = Doc::default();
    for (index, author) in variables.texts("author").into_iter().enumerate() {
        if index > 0 {
            authors.push("; ");
        }
        authors.push(author);
    }
    let has_authors = !authors.is_empty();
    let date = variables.text("date").unwrap_or_default();
    // Without a date the line of the authors ends with a break of its own.
    let ending = (has_authors && date.is_empty())
        .then(cr)
        .unwrap_or_default();
    cat![
        variables.text("title").unwrap_or_default(),
        cr(),
        authors,
        cr(),
        date,
        ending,
    ]
}
