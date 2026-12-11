use super::error;
use folio_core::model::{Block, Inline, MediaReference, MediaStore, Table};
use folio_core::resource::{ConversionContext, ResolvedResource};

pub(super) fn resolve(
    blocks: &mut [Block],
    context: &mut ConversionContext,
    media: &mut MediaStore,
    references: &mut Vec<MediaReference>,
) -> Result<(), crate::registry::FormatError> {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                resolve_inlines(inlines, context, media, references)?;
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    resolve_inlines(line, context, media, references)?;
                }
            }
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => {
                resolve(blocks, context, media, references)?;
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    resolve(item, context, media, references)?;
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    resolve_inlines(term, context, media, references)?;
                    for definition in definitions {
                        resolve(definition, context, media, references)?;
                    }
                }
            }
            Block::Figure(_, caption, body) => {
                if let Some(short) = &mut caption.short {
                    resolve_inlines(short, context, media, references)?;
                }
                resolve(&mut caption.long, context, media, references)?;
                resolve(body, context, media, references)?;
            }
            Block::Table(table) => resolve_table(table, context, media, references)?,
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
    Ok(())
}

fn resolve_table(
    table: &mut Table,
    context: &mut ConversionContext,
    media: &mut MediaStore,
    references: &mut Vec<MediaReference>,
) -> Result<(), crate::registry::FormatError> {
    if let Some(short) = &mut table.caption.short {
        resolve_inlines(short, context, media, references)?;
    }
    resolve(&mut table.caption.long, context, media, references)?;
    for row in table.head.rows.iter_mut().chain(table.foot.rows.iter_mut()) {
        for cell in &mut row.cells {
            resolve(&mut cell.blocks, context, media, references)?;
        }
    }
    for body in &mut table.bodies {
        for row in body
            .intermediate_head
            .iter_mut()
            .chain(body.body_rows.iter_mut())
        {
            for cell in &mut row.cells {
                resolve(&mut cell.blocks, context, media, references)?;
            }
        }
    }
    Ok(())
}

fn resolve_inlines(
    inlines: &mut [Inline],
    context: &mut ConversionContext,
    media: &mut MediaStore,
    references: &mut Vec<MediaReference>,
) -> Result<(), crate::registry::FormatError> {
    for inline in inlines {
        match inline {
            Inline::Image(_, children, target) => {
                resolve_inlines(children, context, media, references)?;
                if let ResolvedResource::Embedded { asset, .. } = context
                    .resolve(&target.url)
                    .map_err(|diagnostic| error(diagnostic.to_string()))?
                {
                    let logical_path = asset
                        .logical_paths
                        .first()
                        .cloned()
                        .ok_or_else(|| error("resolved image has no logical media path"))?;
                    let digest = asset.digest;
                    media
                        .insert(asset)
                        .map_err(|diagnostic| error(diagnostic.to_string()))?;
                    references.push(MediaReference {
                        logical_path,
                        digest,
                    });
                }
            }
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
                resolve_inlines(children, context, media, references)?;
            }
            Inline::Cite(citations, children) => {
                resolve_inlines(children, context, media, references)?;
                for citation in citations {
                    resolve_inlines(&mut citation.prefix, context, media, references)?;
                    resolve_inlines(&mut citation.suffix, context, media, references)?;
                }
            }
            Inline::Note(blocks) => resolve(blocks, context, media, references)?,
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
