//! What can only be settled once the whole document is read: heading levels
//! and identifiers, reference numbers and footnote texts.
use super::inlines::FOOTNOTE_MARK;
use super::parser::Parser;
use crate::tiki::identifiers::{IdentifierOptions, IdentifierRegistry};
use folio_core::model::{Block, Inline, MetaValue, Table};
use std::collections::{BTreeMap, HashMap};

pub(super) fn is_label_span(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Span(attr, children)
            if children.is_empty()
                && matches!(attr.key_values.as_slice(), [(key, _)] if key == "label")
    )
}

/// Remove the span of a label that names a whole table or theorem.
pub(super) fn remove_label(inlines: &mut Vec<Inline>, label: &str) {
    let mut kept = super::builder::Inlines::default();
    for mut inline in std::mem::take(inlines) {
        if is_label_span(&inline)
            && matches!(&inline, Inline::Span(attr, _) if attr.identifier == label)
        {
            continue;
        }
        if let Inline::Emph(children)
        | Inline::Strong(children)
        | Inline::Underline(children)
        | Inline::SmallCaps(children)
        | Inline::Span(_, children) = &mut inline
        {
            remove_label(children, label);
        }
        if matches!(inline, Inline::Space | Inline::SoftBreak) {
            kept.push(inline);
        } else {
            kept.0.push(inline);
        }
    }
    *inlines = kept.0;
}

pub(super) fn remove_table_label(table: &mut Table, label: &str) {
    let mut remove = |blocks: &mut [Block]| {
        for block in blocks {
            if let Block::Plain(inlines) | Block::Para(inlines) = block {
                remove_label(inlines, label);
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

/// Set the text of a theorem in italics, notes included.
pub(super) fn emphasize(blocks: &mut [Block]) {
    walk(
        blocks,
        &mut |block| {
            if let Block::Plain(inlines) | Block::Para(inlines) = block
                && !matches!(inlines.as_slice(), [Inline::Image(..)])
            {
                *inlines = vec![Inline::Emph(std::mem::take(inlines))];
            }
        },
        &mut |_| {},
    );
}

/// Apply `on_block` and `on_inline` to every block and inline in document
/// order, containers before their content.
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

/// Text in a box: its spaces do not break lines.
pub(super) fn unbreakable(inlines: &mut [Inline]) {
    walk_inlines(inlines, &mut |_| {}, &mut |inline| match inline {
        Inline::Space | Inline::SoftBreak => *inline = Inline::Str("\u{a0}".to_owned()),
        Inline::LineBreak => *inline = Inline::Str(String::new()),
        _ => {}
    });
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

/// Bytes of footnote text that repeated marks may copy.
const MAX_COPIED_NOTES: usize = 32 * 1024 * 1024;

/// The size of a note, estimated from its text.
fn text_length(blocks: &mut [Block]) -> usize {
    let mut length = 16;
    walk(blocks, &mut |_| {}, &mut |inline| {
        length += match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => text.len(),
            _ => 16,
        };
    });
    length
}

impl Parser<'_> {
    pub(super) fn finish(
        &mut self,
        blocks: &mut [Block],
        identifiers: IdentifierOptions,
    ) -> BTreeMap<String, MetaValue> {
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
        let labels: HashMap<_, _> = std::mem::take(&mut self.labels).into_iter().collect();
        let mut notes = std::mem::take(&mut self.footnote_texts);
        for blocks in notes.values_mut() {
            // A note does not hold another note's mark.
            walk(blocks, &mut |_| {}, &mut |inline| {
                if matches!(inline, Inline::RawInline(format, _) if format == FOOTNOTE_MARK) {
                    *inline = Inline::Str(String::new());
                }
            });
        }
        let mut copied = 0;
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
                *inline = match notes.get_mut(number) {
                    Some(blocks) if copied < MAX_COPIED_NOTES => {
                        copied += text_length(blocks);
                        Inline::Note(blocks.clone())
                    }
                    _ => Inline::Str(String::new()),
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
        let mut metadata = BTreeMap::new();
        for (key, mut value) in std::mem::take(&mut self.metadata) {
            walk_metadata(&mut value, &mut resolve);
            let merged = match (metadata.remove(&key), value) {
                (None, value) => value,
                (Some(MetaValue::List(mut values)), MetaValue::List(more)) => {
                    values.extend(more);
                    MetaValue::List(values)
                }
                (Some(MetaValue::List(mut values)), value) => {
                    values.push(value);
                    MetaValue::List(values)
                }
                (Some(first), value) => MetaValue::List(vec![first, value]),
            };
            metadata.insert(key, merged);
        }
        metadata
    }
}
