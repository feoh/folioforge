//! Joining the inline content of neighboring runs.
//!
//! Word repeats formatting on every run. Runs that share formatting are joined
//! under one wrapper, and spaces at the edge of a wrapper move out of it.
use folio_core::model::{Attr, Block, Inline, Target};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Wrapper {
    Emph,
    Strong,
    SmallCaps,
    Strikeout,
    Superscript,
    Subscript,
    Underline,
    Span(Attr),
    Link(Attr, Target),
}

impl Wrapper {
    pub(crate) fn wrap(self, content: Vec<Inline>) -> Inline {
        match self {
            Self::Emph => Inline::Emph(content),
            Self::Strong => Inline::Strong(content),
            Self::SmallCaps => Inline::SmallCaps(content),
            Self::Strikeout => Inline::Strikeout(content),
            Self::Superscript => Inline::Superscript(content),
            Self::Subscript => Inline::Subscript(content),
            Self::Underline => Inline::Underline(content),
            Self::Span(attr) => Inline::Span(attr, content),
            Self::Link(attr, target) => Inline::Link(attr, content, target),
        }
    }

    fn is_wrapped(inline: &Inline) -> bool {
        matches!(
            inline,
            Inline::Emph(_)
                | Inline::Strong(_)
                | Inline::SmallCaps(_)
                | Inline::Strikeout(_)
                | Inline::Superscript(_)
                | Inline::Subscript(_)
                | Inline::Underline(_)
                | Inline::Span(..)
                | Inline::Link(..)
        )
    }

    fn unwrap(inline: Inline) -> Result<(Self, Vec<Inline>), Box<Inline>> {
        Ok(match inline {
            Inline::Emph(content) => (Self::Emph, content),
            Inline::Strong(content) => (Self::Strong, content),
            Inline::SmallCaps(content) => (Self::SmallCaps, content),
            Inline::Strikeout(content) => (Self::Strikeout, content),
            Inline::Superscript(content) => (Self::Superscript, content),
            Inline::Subscript(content) => (Self::Subscript, content),
            Inline::Underline(content) => (Self::Underline, content),
            Inline::Span(attr, content) => (Self::Span(attr), content),
            Inline::Link(attr, content, target) => (Self::Link(attr, target), content),
            other => return Err(Box::new(other)),
        })
    }
}

/// Wrap in the given order, outermost first, keeping formatting without
/// content; what it is joined to decides whether it matters.
pub(super) fn stack_open(wrappers: Vec<Wrapper>, content: Vec<Inline>) -> Vec<Inline> {
    wrappers
        .into_iter()
        .rev()
        .fold(content, |content, wrapper| vec![wrapper.wrap(content)])
}

/// Wrap in the given order, outermost first.
pub(super) fn stack(wrappers: Vec<Wrapper>, content: Vec<Inline>) -> Vec<Inline> {
    // An empty span still marks a place in the text; empty formatting is nothing.
    let is_empty = content.is_empty();
    wrappers
        .into_iter()
        .rev()
        .filter(|wrapper| !is_empty || matches!(wrapper, Wrapper::Span(_)))
        .fold(content, |content, wrapper| vec![wrapper.wrap(content)])
}

fn unstack(mut content: Vec<Inline>) -> (Vec<Wrapper>, Vec<Inline>) {
    let mut wrappers = Vec::new();
    while content.len() == 1 {
        match Wrapper::unwrap(content.remove(0)) {
            Ok((wrapper, inner)) => {
                wrappers.push(wrapper);
                content = inner;
            }
            Err(inline) => {
                content.push(*inline);
                break;
            }
        }
    }
    (wrappers, content)
}

fn is_space(inline: &Inline) -> bool {
    matches!(inline, Inline::Space | Inline::SoftBreak)
}

/// Append one inline, merging text, spaces and equal formatting.
pub(crate) fn push(output: &mut Vec<Inline>, next: Inline) {
    let unmerged = match output.last_mut() {
        Some(last) => merge(last, next),
        None => Some(next),
    };
    output.extend(unmerged);
}

/// Merge an inline into the one before it, or give it back.
fn merge(last: &mut Inline, next: Inline) -> Option<Inline> {
    match (&mut *last, next) {
        (Inline::Str(left), Inline::Str(right)) => left.push_str(&right),
        (Inline::Space | Inline::SoftBreak, Inline::Space) | (Inline::LineBreak, Inline::Space) => {
        }
        (Inline::Space, right @ (Inline::SoftBreak | Inline::LineBreak)) => *last = right,
        (Inline::SoftBreak, Inline::SoftBreak) | (Inline::LineBreak, Inline::SoftBreak) => {}
        (Inline::SoftBreak, Inline::LineBreak) => *last = Inline::LineBreak,
        (Inline::Emph(left), Inline::Emph(right))
        | (Inline::Strong(left), Inline::Strong(right))
        | (Inline::Underline(left), Inline::Underline(right))
        | (Inline::Strikeout(left), Inline::Strikeout(right))
        | (Inline::Superscript(left), Inline::Superscript(right))
        | (Inline::Subscript(left), Inline::Subscript(right))
        | (Inline::SmallCaps(left), Inline::SmallCaps(right)) => extend(left, right),
        (_, next) => return Some(next),
    }
    None
}

/// Merge neighbours where they are, without a second list. The first `merged`
/// inlines are left alone.
fn merge_neighbours(inlines: &mut Vec<Inline>, merged: usize) {
    let mut index = 0;
    inlines.dedup_by(|next, last| {
        index += 1;
        if index < merged {
            return false;
        }
        match merge(last, std::mem::replace(next, Inline::Space)) {
            Some(unmerged) => {
                *next = unmerged;
                false
            }
            None => true,
        }
    });
}

pub(crate) fn extend(output: &mut Vec<Inline>, items: Vec<Inline>) {
    if output.is_empty() {
        *output = items;
        merge_neighbours(output, 0);
        return;
    }
    for item in items {
        push(output, item);
    }
}

/// Split off the spaces at both ends: (leading, middle, trailing). A tracked
/// change keeps its spaces inside.
fn split_spaces(
    wrappers: &[Wrapper],
    mut content: Vec<Inline>,
) -> (Vec<Inline>, Vec<Inline>, Vec<Inline>) {
    let is_revision = |wrapper: &Wrapper| {
        matches!(wrapper, Wrapper::Span(attr)
            if attr.classes == ["insertion"] || attr.classes == ["deletion"])
    };
    if wrappers.iter().any(is_revision) {
        return (vec![], content, vec![]);
    }
    let start = content.iter().take_while(|item| is_space(item)).count();
    let mut middle = content.split_off(start);
    let kept = middle.len()
        - middle
            .iter()
            .rev()
            .take_while(|item| is_space(item))
            .count();
    let trailing = middle.split_off(kept);
    (content, middle, trailing)
}

/// Wrap content, leaving the spaces at its ends outside.
pub(crate) fn space_out(wrappers: Vec<Wrapper>, content: Vec<Inline>) -> Vec<Inline> {
    let (mut output, middle, trailing) = split_spaces(&wrappers, content);
    extend(&mut output, stack(wrappers, middle));
    extend(&mut output, trailing);
    output
}

fn combine_edges(left: Inline, right: Inline) -> Vec<Inline> {
    let (mut left_wrappers, left_content) = unstack(vec![left]);
    let (mut right_wrappers, right_content) = unstack(vec![right]);
    let mut shared = Vec::new();
    left_wrappers.retain(|wrapper| {
        let position = right_wrappers.iter().position(|other| other == wrapper);
        if let Some(position) = position {
            shared.push(right_wrappers.remove(position));
        }
        position.is_none()
    });
    if shared.is_empty() {
        if left_content.is_empty() && right_content.is_empty() {
            left_wrappers.append(&mut right_wrappers);
            return stack(left_wrappers, vec![]);
        }
        // Only the spaces where the two meet move out.
        let (mut kept, left_middle, trailing) = split_spaces(&left_wrappers, left_content);
        kept.extend(left_middle);
        let (mut leading, right_middle, right_trailing) =
            split_spaces(&right_wrappers, right_content);
        let mut output = stack(left_wrappers, kept);
        extend(&mut output, trailing);
        extend(&mut output, std::mem::take(&mut leading));
        let mut kept = right_middle;
        kept.extend(right_trailing);
        extend(&mut output, stack(right_wrappers, kept));
        return output;
    }
    let mut inner = stack(left_wrappers, left_content);
    combine(&mut inner, stack(right_wrappers, right_content));
    stack(shared, inner)
}

/// Join two stretches of text, merging the formatting where they meet.
pub(super) fn combine(left: &mut Vec<Inline>, mut right: Vec<Inline>) {
    let first = right
        .first_mut()
        .map(|first| std::mem::replace(first, Inline::Space));
    match (left.pop(), first) {
        (Some(last), Some(first)) => extend(left, combine_edges(last, first)),
        (Some(last), None) => {
            let (wrappers, content) = unstack(vec![last]);
            let (mut kept, middle, trailing) = split_spaces(&wrappers, content);
            kept.extend(middle);
            extend(left, stack(wrappers, kept));
            extend(left, trailing);
        }
        (None, Some(first)) => {
            let (wrappers, content) = unstack(vec![first]);
            let (leading, mut kept, trailing) = split_spaces(&wrappers, content);
            kept.extend(trailing);
            left.extend(leading);
            extend(left, stack(wrappers, kept));
        }
        (None, None) => {}
    }
    if right.len() > left.len() {
        // The longer list keeps its place in memory.
        let merged = left.len();
        right.splice(..1, left.drain(..));
        merge_neighbours(&mut right, merged);
        *left = right;
        return;
    }
    for item in right.into_iter().skip(1) {
        push(left, item);
    }
}

/// Move the spaces at the ends of finished text out of its formatting.
pub(super) fn settle(content: &mut Vec<Inline>) {
    if !content.iter().any(Wrapper::is_wrapped) {
        merge_neighbours(content, 0);
        return;
    }
    for inline in std::mem::take(content) {
        let (wrappers, inner) = unstack(vec![inline]);
        extend(content, space_out(wrappers, inner));
    }
}

/// Text split into words. Only the ASCII blanks separate words; a no-break
/// space belongs to its word.
pub(crate) fn text(source: &str) -> Vec<Inline> {
    let mut output = Vec::new();
    let mut word = String::new();
    for character in source.chars() {
        let separator = match character {
            ' ' | '\t' => Inline::Space,
            '\n' | '\r' => Inline::SoftBreak,
            _ => {
                word.push(character);
                continue;
            }
        };
        if !word.is_empty() {
            push(&mut output, Inline::Str(std::mem::take(&mut word)));
        }
        push(&mut output, separator);
    }
    if !word.is_empty() {
        push(&mut output, Inline::Str(word));
    }
    output
}

fn is_blank(inline: &Inline) -> bool {
    is_space(inline) || matches!(inline, Inline::LineBreak)
}

pub(super) fn trim(content: &mut Vec<Inline>) {
    while content.last().is_some_and(is_blank) {
        content.pop();
    }
    let start = content.iter().take_while(|item| is_blank(item)).count();
    content.drain(..start);
}

/// Call `visit` on every inline list, innermost first, so that it can edit it.
pub(in crate::docx) fn for_each_inline_list(
    blocks: &mut [Block],
    visit: &mut dyn FnMut(&mut Vec<Inline>),
) {
    for block in blocks {
        match block {
            Block::Plain(content) | Block::Para(content) | Block::Header(_, _, content) => {
                visit_inlines(content, visit);
            }
            Block::LineBlock(lines) => {
                for line in lines {
                    visit_inlines(line, visit);
                }
            }
            Block::BlockQuote(children) | Block::Div(_, children) => {
                for_each_inline_list(children, visit);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    for_each_inline_list(item, visit);
                }
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    visit_inlines(term, visit);
                    for definition in definitions {
                        for_each_inline_list(definition, visit);
                    }
                }
            }
            Block::Figure(_, caption, content) => {
                if let Some(short) = &mut caption.short {
                    visit_inlines(short, visit);
                }
                for_each_inline_list(&mut caption.long, visit);
                for_each_inline_list(content, visit);
            }
            Block::Table(table) => {
                if let Some(short) = &mut table.caption.short {
                    visit_inlines(short, visit);
                }
                for_each_inline_list(&mut table.caption.long, visit);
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
                        for_each_inline_list(&mut cell.blocks, visit);
                    }
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
}

fn visit_inlines(content: &mut Vec<Inline>, visit: &mut dyn FnMut(&mut Vec<Inline>)) {
    for inline in content.iter_mut() {
        match inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => visit_inlines(children, visit),
            Inline::Note(blocks) => for_each_inline_list(blocks, visit),
            Inline::Str(_)
            | Inline::Code(..)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(..)
            | Inline::RawInline(..) => {}
        }
    }
    visit(content);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joining_gives_the_same_text_whichever_side_is_longer() {
        let words = |text: &str| -> Vec<Inline> {
            // Neighbours that are not merged yet.
            text.chars()
                .map(|character| match character {
                    ' ' => Inline::Space,
                    letter => Inline::Str(letter.to_string()),
                })
                .collect()
        };
        for (left, right, expected) in [
            ("a", "b  cd e", "ab cd e"),
            ("a  ", " b c d", "a b c d"),
            ("a b c d ", " e", "a b c d e"),
            ("", " a bb", " a bb"),
        ] {
            let mut joined = Vec::new();
            extend(&mut joined, words(left));
            combine(&mut joined, words(right));
            assert_eq!(joined, text(expected), "{left:?} and {right:?}");
            settle(&mut joined);
            assert_eq!(joined, text(expected));
        }
    }
}
