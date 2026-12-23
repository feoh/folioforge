//! Complete OpenDocument content documents around the text itself.
use super::content::ContentWriter;
use crate::{
    layout::{Doc, text},
    registry::{FormatError, FormatOptions},
    template::{self, FragmentWriter, words},
};
use folio_core::model::*;
use std::collections::BTreeMap;

impl FragmentWriter for ContentWriter<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(ContentWriter::inlines(self, inlines)?.chomp())
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        ContentWriter::blocks(self, blocks)
    }
}

/// The content document made from the template.
pub(crate) fn content_document(
    writer: &mut ContentWriter<'_>,
    blocks: &[Block],
    metadata: &BTreeMap<String, MetaValue>,
    options: &FormatOptions,
) -> Result<String, FormatError> {
    let mut document = Document::empty();
    document.metadata.clone_from(metadata);
    // The abstract has a style of its own.
    let summary = match document.metadata.remove("abstract") {
        Some(MetaValue::Blocks(blocks)) => blocks,
        Some(MetaValue::Inlines(inlines)) => vec![Block::Para(inlines)],
        Some(MetaValue::String(source)) => vec![Block::Para(words(&source))],
        _ => Vec::new(),
    };
    let mut variables = template::context(&document, options, writer)?;
    if !summary.is_empty() {
        variables.define("abstract", writer.styled_blocks("Abstract", &summary)?);
    }
    let body = writer.blocks(blocks)?;
    variables.define("toc", options.table_of_contents);
    variables.define("toc-depth", options.toc_depth.to_string());
    // The template indents them.
    let styles = writer.automatic_styles();
    let styles = styles
        .lines()
        .map(|line| line.strip_prefix("    ").unwrap_or(line))
        .collect::<Vec<_>>();
    variables.define("automatic-styles", text(&styles.join("\n")));
    template::fill("opendocument", options, variables, body)
}
