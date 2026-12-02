//! Inline sequence concatenation with the reference builder's merge rules.
use folio_core::model::Inline;

/// Append `next`, merging it with the current last inline the way the
/// reference document builder does when two inline sequences are joined:
/// adjacent text is fused, adjacent emphasis/strong lists are concatenated,
/// and runs of spaces and line breaks collapse.
pub(super) fn push(out: &mut Vec<Inline>, next: Inline) {
    let Some(last) = out.last_mut() else {
        out.push(next);
        return;
    };
    match (last, next) {
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak, Inline::Space | Inline::SoftBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
        (last @ (Inline::Space | Inline::SoftBreak), next @ Inline::LineBreak)
        | (last @ Inline::Space, next @ Inline::SoftBreak) => *last = next,
        (Inline::Str(text), Inline::Str(more)) => text.push_str(&more),
        (Inline::Emph(items), Inline::Emph(more))
        | (Inline::Strong(items), Inline::Strong(more))
        | (Inline::Underline(items), Inline::Underline(more))
        | (Inline::Strikeout(items), Inline::Strikeout(more))
        | (Inline::Superscript(items), Inline::Superscript(more))
        | (Inline::Subscript(items), Inline::Subscript(more)) => items.extend(more),
        (_, next) => out.push(next),
    }
}

/// Append a whole sequence; only its first element can merge.
pub(super) fn extend(out: &mut Vec<Inline>, more: Vec<Inline>) {
    let mut more = more.into_iter();
    if let Some(first) = more.next() {
        push(out, first);
        out.extend(more);
    }
}

/// Drop leading and trailing spaces and soft breaks (line breaks are kept).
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

    fn str(text: &str) -> Inline {
        Inline::Str(text.to_owned())
    }

    #[test]
    fn fuses_text_and_collapses_breaks() {
        let mut out = vec![str("a")];
        push(&mut out, str("b"));
        push(&mut out, Inline::Space);
        push(&mut out, Inline::Space);
        push(&mut out, Inline::LineBreak);
        push(&mut out, Inline::Space);
        assert_eq!(out, vec![str("ab"), Inline::LineBreak]);
    }

    #[test]
    fn concatenates_adjacent_emphasis_without_fusing_its_text() {
        let mut out = vec![Inline::Emph(vec![str("a")])];
        push(&mut out, Inline::Emph(vec![str("b")]));
        assert_eq!(out, vec![Inline::Emph(vec![str("a"), str("b")])]);
    }

    #[test]
    fn trims_spaces_but_keeps_line_breaks() {
        let trimmed = trim(vec![
            Inline::Space,
            Inline::LineBreak,
            str("x"),
            Inline::SoftBreak,
        ]);
        assert_eq!(trimmed, vec![Inline::LineBreak, str("x")]);
    }
}
