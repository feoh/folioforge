//! Inline-sequence semantics of the pandoc-types builder used by Pandoc's
//! vimwiki reader: junction melding on concatenation, `trimInlines`, and
//! `stringify`.

use folio_core::model::{Block, Inline, QuoteType};

/// Append `next` to `acc`, melding the two inlines at the junction exactly as
/// the pandoc-types `Inlines` semigroup does.
pub(super) fn cat(acc: &mut Vec<Inline>, next: Vec<Inline>) {
    let mut next = next.into_iter();
    let Some(first) = next.next() else {
        return;
    };
    match acc.pop() {
        None => acc.push(first),
        Some(last) => match (last, first) {
            (Inline::Space, Inline::Space) => acc.push(Inline::Space),
            (Inline::Space, Inline::SoftBreak)
            | (Inline::SoftBreak, Inline::Space)
            | (Inline::SoftBreak, Inline::SoftBreak) => acc.push(Inline::SoftBreak),
            (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => acc.push(Inline::LineBreak),
            (Inline::Str(mut left), Inline::Str(right)) => {
                left.push_str(&right);
                acc.push(Inline::Str(left));
            }
            (Inline::Emph(mut left), Inline::Emph(right)) => {
                left.extend(right);
                acc.push(Inline::Emph(left));
            }
            (Inline::Underline(mut left), Inline::Underline(right)) => {
                left.extend(right);
                acc.push(Inline::Underline(left));
            }
            (Inline::Strong(mut left), Inline::Strong(right)) => {
                left.extend(right);
                acc.push(Inline::Strong(left));
            }
            (Inline::Subscript(mut left), Inline::Subscript(right)) => {
                left.extend(right);
                acc.push(Inline::Subscript(left));
            }
            (Inline::Superscript(mut left), Inline::Superscript(right)) => {
                left.extend(right);
                acc.push(Inline::Superscript(left));
            }
            (Inline::Strikeout(mut left), Inline::Strikeout(right)) => {
                left.extend(right);
                acc.push(Inline::Strikeout(left));
            }
            (last, first) => {
                acc.push(last);
                acc.push(first);
            }
        },
    }
    acc.extend(next);
}

fn is_break(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Space | Inline::SoftBreak | Inline::LineBreak
    )
}

/// `trimInlines`: drop leading and trailing spaces and breaks.
pub(super) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while inlines.last().is_some_and(is_break) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_break(inline)).count();
    inlines.drain(..leading);
    inlines
}

/// Pandoc's `stringify` for inline content (notes are dropped, quotes are
/// rendered with typographic quotation marks).
pub(super) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    stringify_into(inlines, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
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
            | Inline::Image(_, children, _) => stringify_into(children, out),
            Inline::Quoted(QuoteType::SingleQuote, children) => {
                out.push('\u{2018}');
                stringify_into(children, out);
                out.push('\u{2019}');
            }
            Inline::Quoted(QuoteType::DoubleQuote, children) => {
                out.push('\u{201C}');
                stringify_into(children, out);
                out.push('\u{201D}');
            }
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

/// Plain-block builder: empty inline content produces no block.
pub(super) fn plain(inlines: Vec<Inline>) -> Vec<Block> {
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concatenation_melds_only_the_junction() {
        let mut acc = vec![Inline::Str("a".into()), Inline::Space];
        cat(&mut acc, vec![Inline::SoftBreak, Inline::Str("b".into())]);
        cat(&mut acc, vec![Inline::Str("c".into())]);
        assert_eq!(
            acc,
            vec![
                Inline::Str("a".into()),
                Inline::SoftBreak,
                Inline::Str("bc".into())
            ]
        );
    }

    #[test]
    fn adjacent_emphasis_lists_concatenate_without_inner_melding() {
        let mut acc = vec![Inline::Emph(vec![Inline::Str("a".into())])];
        cat(&mut acc, vec![Inline::Emph(vec![Inline::Str("b".into())])]);
        assert_eq!(
            acc,
            vec![Inline::Emph(vec![
                Inline::Str("a".into()),
                Inline::Str("b".into())
            ])]
        );
    }
}
