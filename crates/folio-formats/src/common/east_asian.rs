//! CommonMark-family `east_asian_line_breaks` post-processing.
use folio_core::model::{Block, Inline};
use unicode_width::UnicodeWidthChar;

pub(super) fn remove_soft_breaks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                filter_inlines(inlines)
            }
            Block::BlockQuote(children) | Block::Div(_, children) => remove_soft_breaks(children),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    remove_soft_breaks(item);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    filter_inlines(term);
                    for definition in definitions {
                        remove_soft_breaks(definition);
                    }
                }
            }
            Block::Figure(_, caption, children) => {
                if let Some(short) = &mut caption.short {
                    filter_inlines(short);
                }
                remove_soft_breaks(&mut caption.long);
                remove_soft_breaks(children);
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(filter_inlines),
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    filter_inlines(short);
                }
                remove_soft_breaks(&mut table.caption.long);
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
                        remove_soft_breaks(&mut cell.blocks);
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
            Inline::Note(blocks) => remove_soft_breaks(blocks),
            _ => {}
        }
    }
    let mut output = Vec::with_capacity(inlines.len());
    for (index, inline) in inlines.iter().enumerate() {
        let remove = matches!(inline, Inline::SoftBreak)
            && index > 0
            && index + 1 < inlines.len()
            && last_char(&inlines[index - 1]).is_some_and(is_wide)
            && first_char(&inlines[index + 1]).is_some_and(is_wide);
        if !remove {
            output.push(inline.clone());
        }
    }
    *inlines = output;
}

fn is_wide(character: char) -> bool {
    character.width() == Some(2)
}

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
