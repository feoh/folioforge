//! Questions about the document model that several text writers ask.

use crate::layout::{Doc, cr, space};
use crate::registry::FormatOptions;
use crate::writer::{OrderedListCounter, WrapMode};
use folio_core::model::{Block, Inline, ListAttributes, ListNumberStyle, Row, Table};

/// Whether no item of the list starts with a paragraph.
pub(crate) fn is_tight_list(items: &[Vec<Block>]) -> bool {
    items
        .iter()
        .all(|item| matches!(item.first(), None | Some(Block::Plain(_))))
}

/// Whether the blocks end in text that does not close its own paragraph.
pub(crate) fn ends_with_plain(blocks: &[Block]) -> bool {
    matches!(blocks.last(), Some(Block::Plain(_)))
}

pub(crate) fn list_markers(mut attributes: ListAttributes, count: usize) -> Vec<String> {
    if attributes.style == ListNumberStyle::Example {
        attributes.style = ListNumberStyle::Decimal;
    }
    let mut counter = OrderedListCounter::new(attributes);
    (0..count).map(|_| counter.next_marker()).collect()
}

pub(crate) fn all_rows(table: &Table) -> impl Iterator<Item = &Row> {
    table
        .head
        .rows
        .iter()
        .chain(body_rows(table))
        .chain(&table.foot.rows)
}

pub(crate) fn body_rows(table: &Table) -> impl Iterator<Item = &Row> {
    table
        .bodies
        .iter()
        .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
}

/// Whether every cell holds at most one run of text without line breaks.
pub(crate) fn has_simple_cells(table: &Table) -> bool {
    all_rows(table)
        .flat_map(|row| &row.cells)
        .all(|cell| match cell.blocks.as_slice() {
            [] => true,
            [Block::Plain(inlines) | Block::Para(inlines)] => !contains_line_break(inlines),
            _ => false,
        })
}

pub(crate) fn contains_line_break(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::LineBreak => true,
        other => children(other).is_some_and(|inner| contains_line_break(inner)),
    })
}

/// The inline contents of a styling, quoting, linking or grouping inline.
pub(crate) fn children(inline: &Inline) -> Option<&Vec<Inline>> {
    match inline {
        Inline::Emph(inner)
        | Inline::Underline(inner)
        | Inline::Strong(inner)
        | Inline::Strikeout(inner)
        | Inline::Superscript(inner)
        | Inline::Subscript(inner)
        | Inline::SmallCaps(inner)
        | Inline::Quoted(_, inner)
        | Inline::Cite(_, inner)
        | Inline::Link(_, inner, _)
        | Inline::Image(_, inner, _)
        | Inline::Span(_, inner) => Some(inner),
        _ => None,
    }
}

pub(crate) fn children_mut(inline: &mut Inline) -> Option<&mut Vec<Inline>> {
    match inline {
        Inline::Emph(inner)
        | Inline::Underline(inner)
        | Inline::Strong(inner)
        | Inline::Strikeout(inner)
        | Inline::Superscript(inner)
        | Inline::Subscript(inner)
        | Inline::SmallCaps(inner)
        | Inline::Quoted(_, inner)
        | Inline::Cite(_, inner)
        | Inline::Link(_, inner, _)
        | Inline::Image(_, inner, _)
        | Inline::Span(_, inner) => Some(inner),
        _ => None,
    }
}

/// How a source line break is laid out under the wrapping policy.
pub(crate) fn soft_break(options: &FormatOptions) -> Doc {
    match options.wrap {
        WrapMode::Preserve => cr(),
        WrapMode::Auto | WrapMode::None => space(),
    }
}

/// The wrapping width, or `None` when lines are only broken by the document.
pub(crate) fn wrap_columns(options: &FormatOptions) -> Option<usize> {
    (options.wrap == WrapMode::Auto).then_some(options.columns)
}

pub(crate) fn extension(options: &FormatOptions, name: &str, default: bool) -> bool {
    options
        .extensions
        .iter()
        .rev()
        .find(|extension| extension.name == name)
        .map_or(default, |extension| extension.enabled)
}

pub(crate) fn trim_inlines(mut inlines: &[Inline]) -> &[Inline] {
    let blank = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while let [first, rest @ ..] = inlines
        && blank(first)
    {
        inlines = rest;
    }
    while let [rest @ .., last] = inlines
        && blank(last)
    {
        inlines = rest;
    }
    inlines
}

/// Text with formatting, notes and markup removed.
pub(crate) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Quoted(kind, inner) => {
                let (open, close) = match kind {
                    folio_core::model::QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
                    folio_core::model::QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
                };
                out.push(open);
                out.push_str(&stringify(inner));
                out.push(close);
            }
            other => {
                if let Some(inner) = children(other) {
                    out.push_str(&stringify(inner));
                }
            }
        }
    }
    out
}
