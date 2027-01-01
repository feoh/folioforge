//! Complete OpenDocument content documents around the text itself.
use super::{
    content::{ContentWriter, Direction},
    metadata,
};
use crate::{
    layout::{Doc, Node, text},
    registry::{FormatError, FormatOptions},
    template::{self, FragmentWriter},
    xml_doc::{blocks_to_inlines, metadata_text, text_of},
};
use folio_core::model::*;
use std::collections::BTreeMap;

impl FragmentWriter for ContentWriter<'_> {
    fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc, FormatError> {
        Ok(ContentWriter::inlines(self, inlines)?.chomp())
    }

    fn blocks(&mut self, blocks: &[Block]) -> Result<Doc, FormatError> {
        let mut text = ContentWriter::inlines(self, &blocks_to_inlines(blocks))?;
        // Unlike in a field of inlines, the line feeds at the end stay.
        while matches!(
            text.nodes().last(),
            Some(Node::Space | Node::Cr | Node::Blank(_))
        ) {
            text.nodes_mut().pop();
        }
        Ok(text)
    }
}

/// Write in the direction and the language that the document asks for.
pub(crate) fn set_locale(
    writer: &mut ContentWriter<'_>,
    document: &Document,
    options: &FormatOptions,
) {
    let metadata = &document.metadata;
    let given = match metadata.get("dir") {
        Some(MetaValue::String(name)) => Direction::parse(name),
        Some(MetaValue::Inlines(name)) => Direction::parse(&text_of(name)),
        _ => None,
    };
    let is_right_to_left = || {
        metadata::language(document, options).is_some_and(|language| language.is_right_to_left())
    };
    // From left to right is the usual direction, which needs no style.
    writer.direction = match given {
        Some(Direction::LeftToRight) => None,
        Some(Direction::RightToLeft) => given,
        None => is_right_to_left().then_some(Direction::RightToLeft),
    };
    if let Some(language) = metadata.get("lang") {
        writer.caption_labels = crate::html::terms::caption_labels(&metadata_text(language));
    }
}

/// The abstract, which has a style of its own. It takes its place in the order
/// of styles and notes even when only the body is wanted.
pub(crate) fn summary(
    writer: &mut ContentWriter<'_>,
    metadata: &BTreeMap<String, MetaValue>,
) -> Result<Option<Doc>, FormatError> {
    let blocks = match metadata.get("abstract") {
        Some(MetaValue::Blocks(blocks)) => blocks.clone(),
        Some(MetaValue::Inlines(inlines)) => vec![Block::Para(inlines.clone())],
        Some(MetaValue::String(source)) => vec![Block::Para(vec![Inline::Str(source.clone())])],
        _ => return Ok(None),
    };
    writer.styled_blocks("Abstract", &blocks).map(Some)
}

/// The content document made from the template.
pub(crate) fn content_document(
    writer: &mut ContentWriter<'_>,
    blocks: Vec<Block>,
    metadata: &BTreeMap<String, MetaValue>,
    options: &FormatOptions,
) -> Result<String, FormatError> {
    let mut document = Document::empty();
    document.metadata.clone_from(metadata);
    document.metadata.remove("abstract");
    let mut variables = template::context(&document, options, writer)?;
    if let Some(summary) = summary(writer, metadata)? {
        variables.define("abstract", summary);
    }
    let body = writer.blocks(&blocks)?;
    drop(blocks);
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
