//! Inline sequence normalization matching pandoc-types' `Inlines` monoid,
//! plus the placeholders that stand in for footnote references until the
//! whole document has been read.
//!
//! The reference resolves `[1]` against the final set of note definitions
//! (Pandoc's `F` reader monad) and only then concatenates. Concatenation
//! here happens first, so an unresolved reference is a placeholder that
//! never melds; [`super::notes`] melds it with neighbouring `Str`s once it
//! resolves to text. When two `Emph`-like nodes merge, their child lists are
//! joined without melding; a barrier records that boundary if a placeholder
//! sits on it, so later resolution does not meld across it either.
use folio_core::model::{Citation, Inline};

pub(super) type Inlines = Vec<Inline>;

/// A footnote reference awaiting resolution. The Muse reader never emits
/// citations, so an empty citation list cannot collide with real content.
pub(super) fn note_ref(marker: String) -> Inline {
    Inline::Cite(Vec::new(), vec![Inline::Str(marker)])
}

/// The marker text of a placeholder created by [`note_ref`].
pub(super) fn note_ref_marker(inline: &Inline) -> Option<&str> {
    match inline {
        Inline::Cite(citations, content) if citations.is_empty() => match content.as_slice() {
            [Inline::Str(marker)] => Some(marker),
            _ => None,
        },
        _ => None,
    }
}

fn barrier() -> Inline {
    Inline::Cite(Vec::<Citation>::new(), Vec::new())
}

pub(super) fn is_barrier(inline: &Inline) -> bool {
    matches!(inline, Inline::Cite(citations, content) if citations.is_empty() && content.is_empty())
}

fn may_become_str(inline: &Inline) -> bool {
    matches!(inline, Inline::Str(_)) || note_ref_marker(inline).is_some()
}

/// Concatenate the children of two merged nodes (plain list append).
fn join_children(mut left: Inlines, right: Inlines) -> Inlines {
    if let (Some(last), Some(first)) = (left.last(), right.first())
        && may_become_str(last)
        && may_become_str(first)
        && (note_ref_marker(last).is_some() || note_ref_marker(first).is_some())
    {
        left.push(barrier());
    }
    left.extend(right);
    left
}

/// `target <> items` with pandoc-types' boundary melding.
pub(super) fn append(target: &mut Inlines, items: Inlines) {
    let mut items = items.into_iter();
    let Some(first) = items.next() else {
        return;
    };
    let Some(last) = target.pop() else {
        target.push(first);
        target.extend(items);
        return;
    };
    let melded = match (last, first) {
        (Inline::Space, Inline::Space) => Inline::Space,
        (Inline::Space | Inline::SoftBreak, Inline::SoftBreak)
        | (Inline::SoftBreak, Inline::Space) => Inline::SoftBreak,
        (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => Inline::LineBreak,
        (Inline::Str(mut left), Inline::Str(right)) => {
            left.push_str(&right);
            Inline::Str(left)
        }
        (Inline::Emph(left), Inline::Emph(right)) => Inline::Emph(join_children(left, right)),
        (Inline::Underline(left), Inline::Underline(right)) => {
            Inline::Underline(join_children(left, right))
        }
        (Inline::Strong(left), Inline::Strong(right)) => Inline::Strong(join_children(left, right)),
        (Inline::Subscript(left), Inline::Subscript(right)) => {
            Inline::Subscript(join_children(left, right))
        }
        (Inline::Superscript(left), Inline::Superscript(right)) => {
            Inline::Superscript(join_children(left, right))
        }
        (Inline::Strikeout(left), Inline::Strikeout(right)) => {
            Inline::Strikeout(join_children(left, right))
        }
        (last, first) => {
            target.push(last);
            first
        }
    };
    target.push(melded);
    target.extend(items);
}

/// `mconcat` over parsed inline pieces.
pub(super) fn concat(pieces: Vec<Inlines>) -> Inlines {
    let mut out = Vec::new();
    for piece in pieces {
        append(&mut out, piece);
    }
    out
}

/// `trimInlines`: drop leading and trailing `Space`/`SoftBreak`.
pub(super) fn trim(mut inlines: Inlines) -> Inlines {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_space(inline)).count();
    inlines.drain(..leading);
    inlines
}

/// pandoc-types' `text`: words become `Str`, runs of white space become
/// `Space` or, when they contain a line break, `SoftBreak`.
pub(super) fn text(source: &str) -> Inlines {
    let is_space = |ch: char| matches!(ch, ' ' | '\r' | '\n' | '\t');
    let mut out = Vec::new();
    let mut word = String::new();
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if is_space(ch) {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            let mut newline = matches!(ch, '\n' | '\r');
            while let Some(next) = chars.next_if(|next| is_space(*next)) {
                newline |= matches!(next, '\n' | '\r');
            }
            out.push(if newline {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Inline {
        Inline::Str(text.into())
    }

    #[test]
    fn boundary_melding_matches_pandoc_builder() {
        let mut out = vec![s("a"), Inline::Space];
        append(&mut out, vec![Inline::LineBreak, s("b")]);
        append(&mut out, vec![s("c")]);
        assert_eq!(out, [s("a"), Inline::LineBreak, s("bc")]);
        let mut emph = vec![Inline::Emph(vec![s("x")])];
        append(&mut emph, vec![Inline::Emph(vec![s("y")])]);
        assert_eq!(emph, [Inline::Emph(vec![s("x"), s("y")])]);
        let mut breaks = vec![Inline::LineBreak];
        append(&mut breaks, vec![Inline::LineBreak]);
        assert_eq!(breaks, [Inline::LineBreak, Inline::LineBreak]);
        assert_eq!(
            trim(vec![Inline::Space, Inline::LineBreak, Inline::SoftBreak]),
            [Inline::LineBreak]
        );
    }

    #[test]
    fn merged_children_keep_a_barrier_next_to_placeholders() {
        let mut out = vec![Inline::Emph(vec![s("a"), note_ref("[1]".into())])];
        append(&mut out, vec![Inline::Emph(vec![s("b")])]);
        let Inline::Emph(children) = &out[0] else {
            panic!("expected Emph");
        };
        assert_eq!(children.len(), 4);
        assert!(is_barrier(&children[2]));
    }

    #[test]
    fn text_splits_words_and_white_space() {
        assert_eq!(
            text("a  b\n\nc "),
            [
                s("a"),
                Inline::Space,
                s("b"),
                Inline::SoftBreak,
                s("c"),
                Inline::Space
            ]
        );
    }
}
