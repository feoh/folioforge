//! Pandoc's `eastAsianLineBreakFilter` for the `east_asian_line_breaks`
//! extension.
//!
//! Pandoc 3.14 applies the filter after reading when the reader extension is
//! on: a `SoftBreak` whose neighbours' text (by `stringify`) ends and begins
//! with a double-width character is removed. The rewrite is SYB `bottomUp`,
//! so it visits every `[Inline]` in the document, inner lists and shorter
//! list suffixes first.

use folio_core::model::{Block, Caption, Document, Inline, MetaValue, QuoteType, Row};
use unicode_width::UnicodeWidthChar;

pub(super) fn remove_soft_breaks(document: &mut Document) {
    document.metadata.values_mut().for_each(meta);
    blocks(&mut document.blocks);
}

fn meta(value: &mut MetaValue) {
    match value {
        MetaValue::Inlines(list) => inlines(list),
        MetaValue::Blocks(list) => blocks(list),
        MetaValue::List(values) => values.iter_mut().for_each(meta),
        MetaValue::Map(values) => values.values_mut().for_each(meta),
        MetaValue::Bool(_) | MetaValue::String(_) => {}
    }
}

fn is_wide(c: char) -> bool {
    c.width() == Some(2)
}

fn inlines(list: &mut Vec<Inline>) {
    for inline in list.iter_mut() {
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
            | Inline::Image(_, children, _) => inlines(children),
            Inline::Cite(citations, children) => {
                for citation in citations {
                    inlines(&mut citation.prefix);
                    inlines(&mut citation.suffix);
                }
                inlines(children);
            }
            Inline::Note(children) => blocks(children),
            Inline::Str(_)
            | Inline::Code(_, _)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(_, _)
            | Inline::RawInline(_, _) => {}
        }
    }
    let mut start = list.len().saturating_sub(2);
    while start > 0 {
        start -= 1;
        if start + 2 < list.len()
            && matches!(list[start + 1], Inline::SoftBreak)
            && stringify(&list[start])
                .chars()
                .next_back()
                .is_some_and(is_wide)
            && stringify(&list[start + 2])
                .chars()
                .next()
                .is_some_and(is_wide)
        {
            list.remove(start + 1);
        }
    }
}

fn blocks(list: &mut [Block]) {
    for block in list {
        match block {
            Block::Plain(children) | Block::Para(children) | Block::Header(_, _, children) => {
                inlines(children)
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(inlines),
            Block::BlockQuote(children) | Block::Div(_, children) => blocks(children),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                items.iter_mut().for_each(|item| blocks(item))
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    inlines(term);
                    definitions.iter_mut().for_each(|item| blocks(item));
                }
            }
            Block::Table(table) => {
                caption(&mut table.caption);
                let rows: Vec<&mut Row> = table
                    .head
                    .rows
                    .iter_mut()
                    .chain(table.bodies.iter_mut().flat_map(|body| {
                        body.intermediate_head
                            .iter_mut()
                            .chain(body.body_rows.iter_mut())
                    }))
                    .chain(table.foot.rows.iter_mut())
                    .collect();
                for row in rows {
                    for cell in &mut row.cells {
                        blocks(&mut cell.blocks);
                    }
                }
            }
            Block::Figure(_, figure_caption, children) => {
                caption(figure_caption);
                blocks(children);
            }
            Block::CodeBlock(_, _) | Block::RawBlock(_, _) | Block::HorizontalRule => {}
        }
    }
}

fn caption(caption: &mut Caption) {
    if let Some(short) = &mut caption.short {
        inlines(short);
    }
    blocks(&mut caption.long);
}

/// `Text.Pandoc.Shared.stringify` of one inline: notes and citations are
/// dropped, quotes become curly quotation marks, and breaks become spaces.
fn stringify(inline: &Inline) -> String {
    let mut out = String::new();
    stringify_into(inline, &mut out);
    out
}

fn stringify_into(inline: &Inline, out: &mut String) {
    match inline {
        Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
        Inline::RawInline(format, text) => {
            // Pandoc matches the literal pattern `Format "html"`, which
            // compares the text case-sensitively.
            if format == "html" && text.starts_with("<br") {
                out.push(' ');
            }
        }
        Inline::Quoted(quote, children) => {
            let (open, close) = match quote {
                QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
                QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
            };
            out.push(open);
            children.iter().for_each(|child| stringify_into(child, out));
            out.push(close);
        }
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Cite(_, children)
        | Inline::Span(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => {
            children.iter().for_each(|child| stringify_into(child, out))
        }
        Inline::Note(_) => {}
    }
}
