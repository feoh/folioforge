//! What can only be settled once the whole document is read: heading levels
//! and identifiers, reference numbers and footnote texts.
use super::inlines::FOOTNOTE_MARK;
use super::parser::Parser;
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{Block, Inline, MetaValue, Table};

pub(super) fn is_label_span(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Span(attr, children)
            if children.is_empty()
                && matches!(attr.key_values.as_slice(), [(key, _)] if key == "label")
    )
}

/// A label inside a table names the table and leaves no mark in the text.
pub(super) fn remove_label_spans(table: &mut Table) {
    let mut remove = |blocks: &mut [Block]| {
        for block in blocks {
            if let Block::Plain(inlines) | Block::Para(inlines) = block {
                inlines.retain(|inline| !is_label_span(inline));
                let trimmed = super::builder::trim(std::mem::take(inlines));
                *inlines = trimmed;
            }
        }
    };
    remove(&mut table.caption.long);
    each_cell(table, &mut remove);
}

fn each_cell(table: &mut Table, visit: &mut dyn FnMut(&mut [Block])) {
    let bodies = table.bodies.iter_mut().flat_map(|body| {
        body.intermediate_head
            .iter_mut()
            .chain(body.body_rows.iter_mut())
    });
    for row in table
        .head
        .rows
        .iter_mut()
        .chain(bodies)
        .chain(table.foot.rows.iter_mut())
    {
        for cell in &mut row.cells {
            visit(&mut cell.blocks);
        }
    }
}

/// Set the text of a theorem in italics.
pub(super) fn emphasize(block: &mut Block) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => {
            *inlines = vec![Inline::Emph(std::mem::take(inlines))];
        }
        Block::BlockQuote(blocks) | Block::Div(_, blocks) => blocks.iter_mut().for_each(emphasize),
        Block::BulletList(items) | Block::OrderedList(_, items) => {
            items.iter_mut().flatten().for_each(emphasize);
        }
        Block::DefinitionList(items) => items
            .iter_mut()
            .flat_map(|(_, definitions)| definitions)
            .flatten()
            .for_each(emphasize),
        _ => {}
    }
}

/// Apply `on_inline` to every inline, innermost last, and `on_header` to every
/// heading in document order.
pub(super) fn walk(
    blocks: &mut [Block],
    on_block: &mut dyn FnMut(&mut Block),
    on_inline: &mut dyn FnMut(&mut Inline),
) {
    for block in blocks {
        on_block(block);
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                walk_inlines(inlines, on_block, on_inline);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    walk_inlines(line, on_block, on_inline);
                }
            }
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => walk(blocks, on_block, on_inline),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                for item in items {
                    walk(item, on_block, on_inline);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    walk_inlines(term, on_block, on_inline);
                    for definition in definitions {
                        walk(definition, on_block, on_inline);
                    }
                }
            }
            Block::Figure(_, caption, body) => {
                if let Some(short) = &mut caption.short {
                    walk_inlines(short, on_block, on_inline);
                }
                walk(&mut caption.long, on_block, on_inline);
                walk(body, on_block, on_inline);
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    walk_inlines(short, on_block, on_inline);
                }
                walk(&mut table.caption.long, on_block, on_inline);
                each_cell(table, &mut |blocks| walk(blocks, on_block, on_inline));
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

fn walk_inlines(
    inlines: &mut [Inline],
    on_block: &mut dyn FnMut(&mut Block),
    on_inline: &mut dyn FnMut(&mut Inline),
) {
    for inline in inlines {
        on_inline(inline);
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
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _) => walk_inlines(children, on_block, on_inline),
            Inline::Cite(citations, children) => {
                walk_inlines(children, on_block, on_inline);
                for citation in citations {
                    walk_inlines(&mut citation.prefix, on_block, on_inline);
                    walk_inlines(&mut citation.suffix, on_block, on_inline);
                }
            }
            Inline::Note(blocks) => walk(blocks, on_block, on_inline),
            _ => {}
        }
    }
}

fn walk_metadata(value: &mut MetaValue, on_inline: &mut dyn FnMut(&mut Inline)) {
    match value {
        MetaValue::Inlines(inlines) => walk_inlines(inlines, &mut |_| {}, on_inline),
        MetaValue::Blocks(blocks) => walk(blocks, &mut |_| {}, on_inline),
        MetaValue::List(values) => {
            for value in values {
                walk_metadata(value, on_inline);
            }
        }
        MetaValue::Map(values) => {
            for value in values.values_mut() {
                walk_metadata(value, on_inline);
            }
        }
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

impl Parser<'_> {
    pub(super) fn finish(&mut self, blocks: &mut [Block], identifiers: IdentifierOptions) {
        let mut lowest = 1;
        walk(
            blocks,
            &mut |block| {
                if let Block::Header(level, ..) = block {
                    lowest = lowest.min(*level);
                }
            },
            &mut |_| {},
        );
        let labels = std::mem::take(&mut self.labels);
        let notes = std::mem::take(&mut self.footnote_texts);
        let mut resolve = |inline: &mut Inline| match inline {
            Inline::Link(attr, shown, _) => {
                if let [(key, _), (_, label)] = attr.key_values.as_slice()
                    && key == "reference-type"
                    && let Some(number) = labels.get(label)
                {
                    *shown = vec![Inline::Str(number.clone())];
                }
            }
            Inline::RawInline(format, number) if format == FOOTNOTE_MARK => {
                *inline = match notes.get(number) {
                    Some(blocks) => Inline::Note(blocks.clone()),
                    None => Inline::Str(String::new()),
                };
            }
            _ => {}
        };
        let mut registry = IdentifierRegistry::default();
        walk(
            blocks,
            &mut |block| {
                if let Block::Header(level, attr, title) = block {
                    *level += 1 - lowest;
                    if attr.identifier.is_empty() {
                        attr.identifier = registry.register(identifiers, title);
                    } else {
                        registry.reserve(&attr.identifier);
                    }
                }
            },
            &mut resolve,
        );
        for value in self.metadata.values_mut() {
            walk_metadata(value, &mut resolve);
        }
    }
}
