//! Questions about the document model that several text writers ask.

use crate::layout::{Doc, cr, space};
use crate::registry::FormatOptions;
use crate::writer::{OrderedListCounter, WrapMode};
use folio_core::model::{Attr, Block, Cell, Inline, ListAttributes, ListNumberStyle, Row, Table};

/// Whether no item of the list starts with a paragraph. An item that starts
/// with another list is as tight as that list.
pub fn is_tight_list(items: &[Vec<Block>]) -> bool {
    items.iter().all(|item| match item.first() {
        None | Some(Block::Plain(_)) => true,
        Some(Block::BulletList(inner) | Block::OrderedList(_, inner)) => is_tight_list(inner),
        _ => false,
    })
}

/// Whether the blocks end in text that does not close its own paragraph.
pub fn ends_with_plain(blocks: &[Block]) -> bool {
    match blocks.last() {
        Some(Block::Plain(_)) => true,
        Some(Block::DefinitionList(items))
            if blocks[..blocks.len() - 1]
                .iter()
                .all(|block| matches!(block, Block::Plain(_))) =>
        {
            items
                .last()
                .and_then(|(_, definitions)| definitions.last())
                .is_some_and(|definition| ends_with_plain(definition))
        }
        _ => false,
    }
}

/// Whether a tight list goes on right after the item.
pub fn ends_in_line(blocks: &[Block]) -> bool {
    match blocks.last() {
        Some(Block::Plain(_)) => true,
        Some(Block::BulletList(items) | Block::OrderedList(_, items)) => {
            is_tight_list(items) && items.last().is_none_or(|item| ends_in_line(item))
        }
        _ => false,
    }
}

/// Whether the blocks after a section's heading hold no other heading that
/// would end the section.
pub fn stays_in_section(level: i64, blocks: &[Block]) -> bool {
    blocks.iter().all(|block| match block {
        Block::Header(other, _, _) => *other > level,
        Block::Div(_, inner) => stays_in_section(level, inner),
        _ => true,
    })
}

/// Whether a division never becomes the section in it: notebook cells, columns
/// and fragments of slides, unless they claim to be a section.
pub(crate) fn stays_container(attr: &Attr) -> bool {
    let has_class = |names: &[&str]| {
        let mut classes = attr.classes.iter();
        classes.any(|class| names.contains(&class.as_str()))
    };
    has_class(&["cell", "column", "columns", "fragment"]) && !has_class(&["section"])
}

pub fn list_markers(mut attributes: ListAttributes, count: usize) -> Vec<String> {
    if attributes.style == ListNumberStyle::Example {
        attributes.style = ListNumberStyle::Decimal;
    }
    let mut counter = OrderedListCounter::new(attributes);
    (0..count).map(|_| counter.next_marker()).collect()
}

pub fn all_rows(table: &Table) -> impl Iterator<Item = &Row> {
    table
        .head
        .rows
        .iter()
        .chain(body_rows(table))
        .chain(&table.foot.rows)
}

/// The groups of rows that spans stay within, in the order printed.
pub fn row_sections(table: &Table) -> Vec<&[Row]> {
    let mut sections: Vec<&[Row]> = vec![&table.head.rows];
    for part in &table.bodies {
        sections.push(&part.intermediate_head);
        sections.push(&part.body_rows);
    }
    sections.push(&table.foot.rows);
    sections
}

/// The rows as a full grid, with `None` where a span covers a slot.
pub fn full_rows<'a>(
    count: usize,
    rows: impl IntoIterator<Item = &'a Row>,
) -> Vec<Vec<Option<&'a Cell>>> {
    let mut covered = vec![0_i64; count];
    let mut result = Vec::new();
    for row in rows {
        let mut line = vec![None; count];
        let mut column = 0;
        for cell in &row.cells {
            while column < count && covered[column] > 0 {
                column += 1;
            }
            if column >= count {
                break;
            }
            line[column] = Some(cell);
            let span = usize::try_from(cell.column_span).unwrap_or(1).max(1);
            let end = column.saturating_add(span).min(count);
            covered[column..end].fill(cell.row_span.max(1));
            column = end;
        }
        for remaining in &mut covered {
            *remaining = (*remaining - 1).max(0);
        }
        result.push(line);
    }
    result
}

pub fn body_rows(table: &Table) -> impl Iterator<Item = &Row> {
    table
        .bodies
        .iter()
        .flat_map(|body| body.intermediate_head.iter().chain(&body.body_rows))
}

/// Whether every cell holds at most one run of text without line breaks.
pub fn has_simple_cells(table: &Table) -> bool {
    all_rows(table)
        .flat_map(|row| &row.cells)
        .all(|cell| match cell.blocks.as_slice() {
            [] => true,
            [Block::Plain(inlines) | Block::Para(inlines)] => !contains_line_break(inlines),
            _ => false,
        })
}

pub fn contains_line_break(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::LineBreak => true,
        other => children(other).is_some_and(|inner| contains_line_break(inner)),
    })
}

/// The inline contents of a styling, quoting, linking or grouping inline.
pub fn children(inline: &Inline) -> Option<&Vec<Inline>> {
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

/// Whether the inlines or the notes among them hold a line break.
pub fn breaks_lines(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::LineBreak => true,
        Inline::Note(blocks) => {
            let mut found = false;
            visit_inlines(blocks, &mut |inlines| {
                found |= inlines.contains(&Inline::LineBreak);
            });
            found
        }
        other => children(other).is_some_and(|inner| breaks_lines(inner)),
    })
}

/// Visit every list of inlines in the blocks, at any depth.
pub fn visit_inlines(blocks: &[Block], visit: &mut impl FnMut(&[Inline])) {
    fn descend(inlines: &[Inline], visit: &mut impl FnMut(&[Inline])) {
        visit(inlines);
        for inline in inlines {
            if let Inline::Note(blocks) = inline {
                visit_inlines(blocks, visit);
            } else if let Some(inner) = children(inline) {
                descend(inner, visit);
            }
        }
    }
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                descend(inlines, visit);
            }
            Block::LineBlock(lines) => lines.iter().for_each(|line| descend(line, visit)),
            Block::BlockQuote(inner) | Block::Div(_, inner) => visit_inlines(inner, visit),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                items.iter().for_each(|item| visit_inlines(item, visit));
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    descend(term, visit);
                    definitions
                        .iter()
                        .for_each(|definition| visit_inlines(definition, visit));
                }
            }
            Block::Figure(_, caption, content) => {
                visit_inlines(&caption.long, visit);
                visit_inlines(content, visit);
            }
            Block::Table(table) => {
                visit_inlines(&table.caption.long, visit);
                for cell in all_rows(table).flat_map(|row| &row.cells) {
                    visit_inlines(&cell.blocks, visit);
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

/// Edit the lists of inlines that the blocks hold directly, without going
/// into the inlines themselves.
pub fn edit_inline_lists(blocks: &mut [Block], edit: &mut impl FnMut(&mut Vec<Inline>)) {
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => {
                edit(inlines);
            }
            Block::LineBlock(lines) => lines.iter_mut().for_each(&mut *edit),
            Block::BlockQuote(inner) | Block::Div(_, inner) => edit_inline_lists(inner, edit),
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    edit_inline_lists(item, edit);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    edit(term);
                    for definition in definitions {
                        edit_inline_lists(definition, edit);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                edit_inline_lists(&mut caption.long, edit);
                edit_inline_lists(content, edit);
            }
            Block::Table(table) => {
                edit_inline_lists(&mut table.caption.long, edit);
                let bodies = table
                    .bodies
                    .iter_mut()
                    .flat_map(|body| body.intermediate_head.iter_mut().chain(&mut body.body_rows));
                for row in table
                    .head
                    .rows
                    .iter_mut()
                    .chain(bodies)
                    .chain(&mut table.foot.rows)
                {
                    for cell in &mut row.cells {
                        edit_inline_lists(&mut cell.blocks, edit);
                    }
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

pub fn children_mut(inline: &mut Inline) -> Option<&mut Vec<Inline>> {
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
pub fn soft_break(options: &FormatOptions) -> Doc {
    match options.wrap {
        WrapMode::Preserve => cr(),
        WrapMode::Auto | WrapMode::None => space(),
    }
}

/// The wrapping width, or `None` when lines are only broken by the document.
pub fn wrap_columns(options: &FormatOptions) -> Option<usize> {
    (options.wrap == WrapMode::Auto).then_some(options.columns)
}

/// Whether a list item is plain text and a tight list below it. Pandoc drops
/// the line feeds at the end of such an item only.
pub fn is_text_over_tight_list(item: &[Block]) -> bool {
    matches!(item, [Block::Plain(_), Block::BulletList(items) | Block::OrderedList(_, items)]
        if is_tight_list(items))
}

pub fn trim_inlines(mut inlines: &[Inline]) -> &[Inline] {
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
pub fn stringify(inlines: &[Inline]) -> String {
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

pub(crate) use crate::rst::escape_uri;

pub(crate) use crate::vimwiki::uri::is_uri;

/// The path without its extension.
pub fn stem(path: &str) -> &str {
    let name = path.rfind('/').map_or(0, |slash| slash + 1);
    match path[name..].rfind('.') {
        Some(dot) if dot > 0 => &path[..name + dot],
        _ => path,
    }
}

/// A `width` or `height` attribute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dimension {
    amount: f64,
    unit: &'static str,
}

impl Dimension {
    pub fn parse(value: &str) -> Option<Self> {
        let digits = value
            .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
            .unwrap_or(value.len());
        let (number, unit) = value.split_at(digits);
        let unit = match unit {
            "" | "px" => "px",
            "inch" | "in" => "in",
            _ => ["%", "cm", "mm", "pt", "pc", "em"]
                .into_iter()
                .find(|known| *known == unit)?,
        };
        Some(Self {
            amount: number.parse().ok()?,
            unit,
        })
    }

    pub fn percent(self) -> Option<f64> {
        (self.unit == "%").then_some(self.amount)
    }

    /// The length in pixels at 96 dots per inch.
    pub fn pixels(self) -> i64 {
        let inches = match self.unit {
            "px" => return self.amount as i64,
            // Pandoc's own factor, which leaves 2.54cm just below an inch.
            "cm" => self.amount * 0.393_700_787_4,
            "mm" => self.amount * 0.039_370_078_74,
            "pt" => self.amount / 72.0,
            "pc" => self.amount / 6.0,
            "em" => self.amount * 11.0 / 64.0,
            "%" => return 0,
            _ => self.amount,
        };
        (inches * 96.0).floor() as i64
    }
}

impl std::fmt::Display for Dimension {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.unit {
            "px" => write!(formatter, "{}px", self.amount as i64),
            "%" => write!(formatter, "{:?}%", self.amount),
            unit => {
                let number = format!("{:.5}", self.amount);
                let number = number.trim_end_matches('0').trim_end_matches('.');
                write!(formatter, "{number}{unit}")
            }
        }
    }
}

/// Whether a reader could take the start of the text for a list marker.
pub fn begins_with_ordered_marker(source: &str) -> bool {
    let (open, rest) = match source.strip_prefix('(') {
        Some(rest) => (true, rest),
        None => (false, source),
    };
    let label = rest
        .find(|ch: char| !ch.is_ascii_alphanumeric() && ch != '#')
        .map_or(rest, |end| &rest[..end]);
    let known = !label.is_empty()
        && (label == "#"
            || label.chars().all(|ch| ch.is_ascii_digit())
            || (label.len() == 1 && label.chars().all(|ch| ch.is_ascii_alphabetic()))
            || is_roman(label));
    if !known {
        return false;
    }
    let mut after = rest[label.len()..].chars();
    let period = match after.next() {
        Some('.') if !open => true,
        Some(')') => false,
        _ => return false,
    };
    // An initial such as "B. Russell" needs a second space to start a list.
    let initial = period && label.len() == 1 && label.chars().all(|ch| ch.is_ascii_uppercase());
    after.next() == Some(' ') && (!initial || after.next() == Some(' '))
}

fn is_roman(label: &str) -> bool {
    let upper = label.to_ascii_uppercase();
    if label != upper && label != label.to_ascii_lowercase() {
        return false;
    }
    let mut value = 0;
    let mut previous = 0;
    for ch in upper.chars().rev() {
        let digit = match ch {
            'I' => 1,
            'V' => 5,
            'X' => 10,
            'L' => 50,
            'C' => 100,
            'D' => 500,
            'M' => 1000,
            _ => return false,
        };
        value += if digit < previous { -digit } else { digit };
        previous = previous.max(digit);
    }
    crate::writer::roman(value) == upper
}

/// The contents of a formatted inline without the spaces at its edges, and
/// whether each edge had one to print outside the markup.
pub fn split_edge_spaces(inner: &[Inline]) -> (bool, &[Inline], bool) {
    let trimmed = trim_inlines(inner);
    if trimmed.len() == inner.len() {
        return (false, trimmed, false);
    }
    (
        inner.first() == Some(&Inline::Space),
        trimmed,
        inner.last() == Some(&Inline::Space),
    )
}

/// The text of a leading task-list box, as `(done, rest)`.
pub fn task_item(inlines: &[Inline]) -> Option<(bool, &[Inline])> {
    match inlines {
        [Inline::Str(mark), Inline::Space, rest @ ..] if mark == "☐" => Some((false, rest)),
        [Inline::Str(mark), Inline::Space, rest @ ..] if mark == "☒" => Some((true, rest)),
        _ => None,
    }
}

/// Unicode punctuation (general category P), as opposed to symbols.
pub fn is_punctuation(ch: char) -> bool {
    match ch {
        '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '~' => false,
        _ if ch.is_ascii() => ch.is_ascii_punctuation(),
        _ => super::punctuation::contains(ch),
    }
}

/// Leave out the identifiers of links in a table of contents.
pub(crate) fn clear_link_identifiers(contents: &mut [Block]) {
    edit_inline_lists(contents, &mut |inlines| {
        for inline in inlines {
            if let Inline::Link(attr, _, _) = inline {
                attr.identifier.clear();
            }
        }
    });
}

/// Inlines with every line break turned into a space.
pub(crate) fn without_breaks(inlines: &[Inline]) -> Vec<Inline> {
    let mut line = [Block::Plain(one_line(inlines))];
    crate::walk::blocks(&mut line, &mut |part| {
        if let crate::walk::Part::Inline(inline) = part
            && *inline == Inline::LineBreak
        {
            *inline = Inline::Space;
        }
    });
    let [Block::Plain(inlines)] = line else {
        return Vec::new();
    };
    inlines
}

/// Inlines without the line ends of the source, for text that takes one line.
pub(crate) fn one_line(inlines: &[Inline]) -> Vec<Inline> {
    let mut line = [Block::Plain(inlines.to_vec())];
    crate::walk::blocks(&mut line, &mut |part| {
        if let crate::walk::Part::Inline(inline) = part
            && *inline == Inline::SoftBreak
        {
            *inline = Inline::Space;
        }
    });
    let [Block::Plain(inlines)] = line else {
        return Vec::new();
    };
    inlines
}

/// Parts of a document after each of which its notes are written. The first is
/// empty if a heading comes first: what the front matter left is written there.
pub(crate) fn note_ranges(
    blocks: &[Block],
    position: crate::registry::BlockPosition,
) -> Vec<std::ops::Range<usize>> {
    use crate::registry::BlockPosition;
    let mut ranges = Vec::new();
    let mut start = 0;
    for (index, block) in blocks.iter().enumerate() {
        let ends = match position {
            BlockPosition::Block => index > 0,
            BlockPosition::Section => matches!(block, Block::Header(..)),
            BlockPosition::Document => false,
        };
        if ends {
            ranges.push(start..index);
            start = index;
        }
    }
    ranges.push(start..blocks.len());
    ranges
}
