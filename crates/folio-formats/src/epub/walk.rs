//! In-place traversal of document content.

use folio_core::model::{Attr, Block, Caption, Inline, MetaValue, Row};

/// Changes nodes after their children.
pub(super) trait Rewrite {
    fn block(&mut self, _block: &mut Block) {}
    fn inline(&mut self, _inline: &mut Inline) {}
}

/// Goes through the values of metadata in their order.
pub(super) fn fields<'a>(
    values: impl Iterator<Item = &'a mut MetaValue>,
    rewrite: &mut dyn Rewrite,
) {
    for value in values {
        match value {
            MetaValue::Map(values) => fields(Box::new(values.values_mut()) as Values<'_>, rewrite),
            MetaValue::List(values) => fields(Box::new(values.iter_mut()) as Values<'_>, rewrite),
            MetaValue::Inlines(content) => inlines(content, rewrite),
            MetaValue::Blocks(content) => blocks(content, rewrite),
            MetaValue::Bool(_) | MetaValue::String(_) => {}
        }
    }
}

/// One type for all levels, or each would make another function.
type Values<'a> = Box<dyn Iterator<Item = &'a mut MetaValue> + 'a>;

pub(super) fn blocks(blocks: &mut [Block], rewrite: &mut dyn Rewrite) {
    for block in blocks {
        children(block, rewrite);
        rewrite.block(block);
    }
}

fn children(block: &mut Block, rewrite: &mut dyn Rewrite) {
    match block {
        Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
            inlines(content, rewrite);
        }
        Block::LineBlock(lines) => {
            for line in lines {
                inlines(line, rewrite);
            }
        }
        Block::BlockQuote(content) | Block::Div(_, content) => blocks(content, rewrite),
        Block::OrderedList(_, items) | Block::BulletList(items) => {
            for item in items {
                blocks(item, rewrite);
            }
        }
        Block::DefinitionList(items) => {
            for (term, definitions) in items {
                inlines(term, rewrite);
                for definition in definitions {
                    blocks(definition, rewrite);
                }
            }
        }
        Block::Figure(_, figure_caption, content) => {
            caption(figure_caption, rewrite);
            blocks(content, rewrite);
        }
        Block::Table(table) => {
            caption(&mut table.caption, rewrite);
            rows(&mut table.head.rows, rewrite);
            for body in &mut table.bodies {
                rows(&mut body.intermediate_head, rewrite);
                rows(&mut body.body_rows, rewrite);
            }
            rows(&mut table.foot.rows, rewrite);
        }
        Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
    }
}

fn caption(caption: &mut Caption, rewrite: &mut dyn Rewrite) {
    if let Some(short) = &mut caption.short {
        inlines(short, rewrite);
    }
    blocks(&mut caption.long, rewrite);
}

fn rows(rows: &mut [Row], rewrite: &mut dyn Rewrite) {
    for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
        blocks(&mut cell.blocks, rewrite);
    }
}

pub(super) fn inlines(content: &mut [Inline], rewrite: &mut dyn Rewrite) {
    for inline in content {
        match inline {
            Inline::Emph(content)
            | Inline::Underline(content)
            | Inline::Strong(content)
            | Inline::Strikeout(content)
            | Inline::Superscript(content)
            | Inline::Subscript(content)
            | Inline::SmallCaps(content)
            | Inline::Quoted(_, content)
            | Inline::Span(_, content)
            | Inline::Link(_, content, _)
            | Inline::Image(_, content, _) => inlines(content, rewrite),
            Inline::Cite(citations, content) => {
                for citation in citations {
                    inlines(&mut citation.prefix, rewrite);
                    inlines(&mut citation.suffix, rewrite);
                }
                inlines(content, rewrite);
            }
            Inline::Note(content) => blocks(content, rewrite),
            Inline::Str(_)
            | Inline::Code(..)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(..)
            | Inline::RawInline(..) => {}
        }
        rewrite.inline(inline);
    }
}

/// Visit the attributes of a block and of the parts of a table.
pub(super) fn visit_block_attributes(block: &mut Block, visit: &mut dyn FnMut(&mut Attr)) {
    match block {
        Block::Header(_, attr, _)
        | Block::Div(attr, _)
        | Block::CodeBlock(attr, _)
        | Block::Figure(attr, ..) => visit(attr),
        Block::Table(table) => {
            visit(&mut table.attr);
            visit(&mut table.head.attr);
            visit(&mut table.foot.attr);
            let mut rows = table
                .head
                .rows
                .iter_mut()
                .chain(&mut table.foot.rows)
                .collect::<Vec<_>>();
            for body in &mut table.bodies {
                visit(&mut body.attr);
                rows.extend(&mut body.intermediate_head);
                rows.extend(&mut body.body_rows);
            }
            for row in rows {
                visit(&mut row.attr);
                for cell in &mut row.cells {
                    visit(&mut cell.attr);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn visit_inline_attributes(inline: &mut Inline, visit: &mut dyn FnMut(&mut Attr)) {
    if let Inline::Code(attr, _)
    | Inline::Link(attr, _, _)
    | Inline::Image(attr, _, _)
    | Inline::Span(attr, _) = inline
    {
        visit(attr);
    }
}
