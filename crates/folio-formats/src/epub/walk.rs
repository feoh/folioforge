//! In-place traversal of document content.

use folio_core::model::{Block, Caption, Inline, MetaValue, Row};

/// Changes nodes after their children.
pub(super) trait Rewrite {
    fn block(&mut self, _block: &mut Block) {}
    fn inline(&mut self, _inline: &mut Inline) {}
}

pub(super) fn metadata(value: &mut MetaValue, rewrite: &mut dyn Rewrite) {
    match value {
        MetaValue::Inlines(content) => inlines(content, rewrite),
        MetaValue::Blocks(content) => blocks(content, rewrite),
        MetaValue::List(values) => {
            for value in values {
                metadata(value, rewrite);
            }
        }
        MetaValue::Map(fields) => {
            for value in fields.values_mut() {
                metadata(value, rewrite);
            }
        }
        MetaValue::String(_) | MetaValue::Bool(_) => {}
    }
}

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
