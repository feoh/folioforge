//! Inline sequence normalization matching pandoc-types' `Inlines` monoid.
//!
//! Pandoc's builder melds the boundary of two inline sequences: adjacent
//! `Str`s join, runs of spaces collapse, a space next to a line break becomes
//! the line break, and adjacent `Emph`/`Strong`/... merge their children by
//! plain list concatenation (without melding inside).
use folio_core::model::Inline;

pub(super) fn append(target: &mut Vec<Inline>, items: Vec<Inline>) {
    let mut items = items.into_iter();
    let Some(first) = items.next() else {
        return;
    };
    match target.pop() {
        None => target.push(first),
        Some(last) => match (last, first) {
            (Inline::Space, Inline::Space) => target.push(Inline::Space),
            (Inline::Space | Inline::SoftBreak, Inline::SoftBreak)
            | (Inline::SoftBreak, Inline::Space) => target.push(Inline::SoftBreak),
            (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {
                target.push(Inline::LineBreak);
            }
            (Inline::Str(mut left), Inline::Str(right)) => {
                left.push_str(&right);
                target.push(Inline::Str(left));
            }
            (Inline::Emph(mut left), Inline::Emph(right)) => {
                left.extend(right);
                target.push(Inline::Emph(left));
            }
            (Inline::Strong(mut left), Inline::Strong(right)) => {
                left.extend(right);
                target.push(Inline::Strong(left));
            }
            (last, first) => {
                target.push(last);
                target.push(first);
            }
        },
    }
    target.extend(items);
}

/// `mconcat` over parsed inline pieces.
pub(super) fn concat(pieces: Vec<Vec<Inline>>) -> Vec<Inline> {
    let mut out = Vec::new();
    for piece in pieces {
        append(&mut out, piece);
    }
    out
}

/// `trimInlines`: drop leading and trailing `Space`/`SoftBreak`.
pub(super) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_space(inline)).count();
    inlines.drain(..leading);
    inlines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_melding_matches_pandoc_builder() {
        let mut out = vec![Inline::Str("a".into()), Inline::Space];
        append(&mut out, vec![Inline::LineBreak, Inline::Str("b".into())]);
        append(&mut out, vec![Inline::Str("c".into())]);
        assert_eq!(
            out,
            [
                Inline::Str("a".into()),
                Inline::LineBreak,
                Inline::Str("bc".into())
            ]
        );
        let mut emph = vec![Inline::Emph(vec![Inline::Str("x".into())])];
        append(&mut emph, vec![Inline::Emph(vec![Inline::Str("y".into())])]);
        assert_eq!(
            emph,
            [Inline::Emph(vec![
                Inline::Str("x".into()),
                Inline::Str("y".into())
            ])]
        );
        assert_eq!(
            trim(vec![Inline::Space, Inline::LineBreak, Inline::Space]),
            [Inline::LineBreak]
        );
        let mut breaks = vec![Inline::LineBreak];
        append(&mut breaks, vec![Inline::LineBreak]);
        assert_eq!(breaks, [Inline::LineBreak, Inline::LineBreak]);
    }
}
