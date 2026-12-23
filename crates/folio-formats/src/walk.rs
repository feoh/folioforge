//! Changing the parts of a document wherever they are nested.

use folio_core::model::{Attr, Block, Document, Inline, MetaValue, Row};

/// What a walk hands over, before the walk goes into its contents.
#[derive(Debug)]
pub enum Part<'a> {
    Inline(&'a mut Inline),
    FigureAttributes(&'a mut Attr),
    /// Attributes of another block.
    BlockAttributes(&'a mut Attr),
    /// Format and content of a raw block.
    RawBlock(&'a mut String, &'a mut String),
}

pub fn document(document: &mut Document, visit: &mut impl FnMut(Part<'_>)) {
    blocks(&mut document.blocks, visit);
    for value in document.metadata.values_mut() {
        metadata(value, visit);
    }
}

fn metadata(value: &mut MetaValue, visit: &mut impl FnMut(Part<'_>)) {
    match value {
        MetaValue::Map(values) => values
            .values_mut()
            .for_each(|value| metadata(value, &mut *visit)),
        MetaValue::List(values) => values
            .iter_mut()
            .for_each(|value| metadata(value, &mut *visit)),
        MetaValue::Inlines(content) => inlines(content, visit),
        MetaValue::Blocks(content) => blocks(content, visit),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

fn rows<'a>(rows: impl IntoIterator<Item = &'a mut Row>, visit: &mut impl FnMut(Part<'_>)) {
    for cell in rows.into_iter().flat_map(|row| &mut row.cells) {
        blocks(&mut cell.blocks, visit);
    }
}

fn caption(caption: &mut folio_core::model::Caption, visit: &mut impl FnMut(Part<'_>)) {
    if let Some(short) = &mut caption.short {
        inlines(short, visit);
    }
    blocks(&mut caption.long, visit);
}

pub fn blocks(content: &mut [Block], visit: &mut impl FnMut(Part<'_>)) {
    for block in content {
        match block {
            Block::Plain(content) | Block::Para(content) => inlines(content, visit),
            Block::Header(_, attr, content) => {
                visit(Part::BlockAttributes(attr));
                inlines(content, visit);
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(|line| inlines(line, &mut *visit)),
            Block::BlockQuote(content) => blocks(content, visit),
            Block::Div(attr, content) => {
                visit(Part::BlockAttributes(attr));
                blocks(content, visit);
            }
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter_mut().for_each(|item| blocks(item, &mut *visit));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    inlines(term, visit);
                    definitions
                        .iter_mut()
                        .for_each(|definition| blocks(definition, &mut *visit));
                }
            }
            Block::Table(table) => {
                visit(Part::BlockAttributes(&mut table.attr));
                caption(&mut table.caption, visit);
                rows(&mut table.head.rows, visit);
                for body in &mut table.bodies {
                    rows(&mut body.intermediate_head, visit);
                    rows(&mut body.body_rows, visit);
                }
                rows(&mut table.foot.rows, visit);
            }
            Block::Figure(attr, figure_caption, content) => {
                visit(Part::FigureAttributes(attr));
                caption(figure_caption, visit);
                blocks(content, visit);
            }
            Block::CodeBlock(attr, _) => visit(Part::BlockAttributes(attr)),
            Block::RawBlock(format, raw) => visit(Part::RawBlock(format, raw)),
            Block::HorizontalRule => {}
        }
    }
}

fn inlines(content: &mut [Inline], visit: &mut impl FnMut(Part<'_>)) {
    for inline in content {
        visit(Part::Inline(inline));
        match inline {
            Inline::Emph(content)
            | Inline::Underline(content)
            | Inline::Strong(content)
            | Inline::Strikeout(content)
            | Inline::Superscript(content)
            | Inline::Subscript(content)
            | Inline::SmallCaps(content)
            | Inline::Quoted(_, content)
            | Inline::Link(_, content, _)
            | Inline::Image(_, content, _)
            | Inline::Span(_, content) => inlines(content, visit),
            Inline::Cite(citations, content) => {
                for citation in citations {
                    inlines(&mut citation.prefix, visit);
                    inlines(&mut citation.suffix, visit);
                }
                inlines(content, visit);
            }
            Inline::Note(content) => blocks(content, visit),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
}

/// Give images whose path has no extension the extension `extension`.
pub fn add_image_extension(content: &mut [Block], extension: &str) {
    let extension = extension.trim_start_matches('.');
    if extension.is_empty() {
        return;
    }
    blocks(content, &mut |part| {
        let Part::Inline(Inline::Image(_, _, target)) = part else {
            return;
        };
        let name = target.url.rsplit('/').next().unwrap_or_default();
        if !name.contains('.') && !target.url.starts_with("data:") {
            target.url.push('.');
            target.url.push_str(extension);
        }
    });
}

/// Take comments out of raw HTML, which stays even if nothing else is in it.
pub fn strip_comments(content: &mut [Block]) {
    blocks(content, &mut |part| {
        let (Part::RawBlock(format, html) | Part::Inline(Inline::RawInline(format, html))) = part
        else {
            return;
        };
        if format != "html" {
            return;
        }
        while let Some(start) = html.find("<!--") {
            let Some(length) = html[start..].find("-->") else {
                break;
            };
            html.replace_range(start..start + length + 3, "");
        }
    });
}
