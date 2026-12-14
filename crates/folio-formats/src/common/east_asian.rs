//! CommonMark-family `east_asian_line_breaks` post-processing.
use folio_core::model::{Block, Document, Inline, MetaValue};
use unicode_width::UnicodeWidthChar;

pub(super) fn remove_soft_breaks(document: &mut Document) {
    document.metadata.values_mut().for_each(filter_meta);
    filter_blocks(&mut document.blocks);
}

fn filter_meta(value: &mut MetaValue) {
    match value {
        MetaValue::Inlines(inlines) => filter_inlines(inlines),
        MetaValue::Blocks(blocks) => filter_blocks(blocks),
        MetaValue::List(values) => values.iter_mut().for_each(filter_meta),
        MetaValue::Map(values) => values.values_mut().for_each(filter_meta),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

fn filter_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                filter_inlines(inlines)
            }
            Block::BlockQuote(children) | Block::Div(_, children) => filter_blocks(children),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    filter_blocks(item);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    filter_inlines(term);
                    for definition in definitions {
                        filter_blocks(definition);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                if let Some(short) = &mut caption.short {
                    filter_inlines(short);
                }
                filter_blocks(&mut caption.long);
                filter_blocks(children);
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(filter_inlines),
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    filter_inlines(short);
                }
                filter_blocks(&mut table.caption.long);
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
                        filter_blocks(&mut cell.blocks);
                    }
                }
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn filter_inlines(inlines: &mut Vec<Inline>) {
    for inline in inlines.iter_mut() {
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
            | Inline::Image(_, children, _) => filter_inlines(children),
            Inline::Cite(_, children) => filter_inlines(children),
            Inline::Note(blocks) => filter_blocks(blocks),
            _ => {}
        }
    }
    let mut removed = inlines
        .windows(3)
        .enumerate()
        .filter_map(|(index, triple)| {
            (matches!(triple[1], Inline::SoftBreak)
                && last_char(&triple[0]).is_some_and(is_wide)
                && first_char(&triple[2]).is_some_and(is_wide))
            .then_some(index + 1)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    if removed.peek().is_some() {
        let mut index = 0;
        inlines.retain(|_| {
            let keep = removed.next_if_eq(&index).is_none();
            index += 1;
            keep
        });
    }
}

fn is_wide(character: char) -> bool {
    character.width() == Some(2)
}

// Quoted inlines are deliberately opaque at the boundary: stringify's
// curly quote is narrow even when the content starts or ends with CJK.
fn last_char(inline: &Inline) -> Option<char> {
    match inline {
        Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
            text.chars().next_back()
        }
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => Some(' '),
        Inline::Emph(xs)
        | Inline::Underline(xs)
        | Inline::Strong(xs)
        | Inline::Strikeout(xs)
        | Inline::Superscript(xs)
        | Inline::Subscript(xs)
        | Inline::SmallCaps(xs)
        | Inline::Span(_, xs)
        | Inline::Link(_, xs, _)
        | Inline::Image(_, xs, _)
        | Inline::Cite(_, xs) => xs.iter().rev().find_map(last_char),
        _ => None,
    }
}

fn first_char(inline: &Inline) -> Option<char> {
    match inline {
        Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => text.chars().next(),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => Some(' '),
        Inline::Emph(xs)
        | Inline::Underline(xs)
        | Inline::Strong(xs)
        | Inline::Strikeout(xs)
        | Inline::Superscript(xs)
        | Inline::Subscript(xs)
        | Inline::SmallCaps(xs)
        | Inline::Span(_, xs)
        | Inline::Link(_, xs, _)
        | Inline::Image(_, xs, _)
        | Inline::Cite(_, xs) => xs.iter().find_map(first_char),
        _ => None,
    }
}
