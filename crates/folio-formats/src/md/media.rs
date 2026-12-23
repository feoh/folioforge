use crate::registry::FormatError;
use folio_core::model::{Block, Caption, Document, Inline, MediaAsset, MediaReference, MetaValue};
use folio_core::resource::{ConversionContext, ResolvedResource};

pub(crate) fn resolve_embedded_images(
    document: &mut Document,
    context: &mut ConversionContext,
    format: &str,
) -> Result<(), FormatError> {
    let mut media_references = Vec::new();
    resolve_blocks(&mut document.blocks, context, &mut media_references, format)?;
    for value in document.metadata.values_mut() {
        resolve_metadata(value, context, &mut media_references, format)?;
    }
    for (asset, logical_path) in media_references {
        let digest = asset.digest;
        document
            .media
            .insert(asset)
            .map_err(|error| FormatError::new(format, error.to_string()))?;
        document.media_references.push(MediaReference {
            logical_path,
            digest,
        });
    }
    Ok(())
}

fn resolve_metadata(
    value: &mut MetaValue,
    context: &mut ConversionContext,
    media_references: &mut Vec<(MediaAsset, String)>,
    format: &str,
) -> Result<(), FormatError> {
    match value {
        MetaValue::Map(values) => {
            for value in values.values_mut() {
                resolve_metadata(value, context, media_references, format)?;
            }
        }
        MetaValue::List(values) => {
            for value in values {
                resolve_metadata(value, context, media_references, format)?;
            }
        }
        MetaValue::Inlines(inlines) => resolve_inlines(inlines, context, media_references, format)?,
        MetaValue::Blocks(blocks) => resolve_blocks(blocks, context, media_references, format)?,
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
    Ok(())
}

fn resolve_blocks(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    media_references: &mut Vec<(MediaAsset, String)>,
    format: &str,
) -> Result<(), FormatError> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve_inlines(inlines, context, media_references, format)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_inlines(line, context, media_references, format)?;
                }
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => {
                resolve_blocks(inner, context, media_references, format)?;
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    resolve_blocks(item, context, media_references, format)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_inlines(term, context, media_references, format)?;
                    for definition in definitions {
                        resolve_blocks(definition, context, media_references, format)?;
                    }
                }
            }
            Block::Table(table) => {
                resolve_caption(&mut table.caption, context, media_references, format)?;
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                {
                    for cell in &mut row.cells {
                        resolve_blocks(&mut cell.blocks, context, media_references, format)?;
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                resolve_caption(caption, context, media_references, format)?;
                resolve_blocks(content, context, media_references, format)?;
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn resolve_caption(
    caption: &mut Caption,
    context: &mut ConversionContext,
    media_references: &mut Vec<(MediaAsset, String)>,
    format: &str,
) -> Result<(), FormatError> {
    if let Some(short) = &mut caption.short {
        resolve_inlines(short, context, media_references, format)?;
    }
    resolve_blocks(&mut caption.long, context, media_references, format)
}

fn resolve_inlines(
    inlines: &mut [Inline],
    context: &mut ConversionContext,
    media_references: &mut Vec<(MediaAsset, String)>,
    format: &str,
) -> Result<(), FormatError> {
    for inline in inlines {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _) => {
                resolve_inlines(children, context, media_references, format)?;
            }
            Inline::Image(_, children, target) => {
                resolve_inlines(children, context, media_references, format)?;
                if !target
                    .url
                    .get(..5)
                    .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
                {
                    continue;
                }
                let resolved = match context.resolve(&target.url) {
                    Err(error) if error.code.is_limit() => {
                        return Err(FormatError::new(format, error.to_string()));
                    }
                    resolved => resolved,
                };
                if let Ok(ResolvedResource::Embedded { asset, .. }) = resolved {
                    let logical_path = asset.logical_paths.first().cloned().ok_or_else(|| {
                        FormatError::new(format, "embedded image has no logical media path")
                    })?;
                    media_references.push((asset, logical_path));
                }
            }
            Inline::Cite(citations, children) => {
                resolve_inlines(children, context, media_references, format)?;
                for citation in citations {
                    resolve_inlines(&mut citation.prefix, context, media_references, format)?;
                    resolve_inlines(&mut citation.suffix, context, media_references, format)?;
                }
            }
            Inline::Note(blocks) => {
                resolve_blocks(blocks, context, media_references, format)?;
            }
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
    Ok(())
}
