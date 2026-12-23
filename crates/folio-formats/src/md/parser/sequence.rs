//! Inline sequences with the adjacency rules Pandoc readers rely on.
use folio_core::model::Inline;

/// Append one inline, merging it with its predecessor where the document model
/// treats the pair as one node (adjacent text, repeated spaces, equal styles).
pub(super) fn push(out: &mut Vec<Inline>, inline: Inline) {
    let Some(last) = out.last_mut() else {
        out.push(inline);
        return;
    };
    match (last, inline) {
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak, Inline::Space | Inline::SoftBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
        (last @ Inline::Space, next @ (Inline::SoftBreak | Inline::LineBreak))
        | (last @ Inline::SoftBreak, next @ Inline::LineBreak) => *last = next,
        (Inline::Str(text), Inline::Str(next)) => text.push_str(&next),
        // Pandoc does not join the text of the two.
        (Inline::Emph(children), Inline::Emph(next))
        | (Inline::Underline(children), Inline::Underline(next))
        | (Inline::Strong(children), Inline::Strong(next))
        | (Inline::Strikeout(children), Inline::Strikeout(next))
        | (Inline::Superscript(children), Inline::Superscript(next))
        | (Inline::Subscript(children), Inline::Subscript(next)) => children.extend(next),
        (_, inline) => out.push(inline),
    }
}

pub(super) fn extend(out: &mut Vec<Inline>, inlines: impl IntoIterator<Item = Inline>) {
    for inline in inlines {
        push(out, inline);
    }
}

pub(super) fn text(out: &mut Vec<Inline>, text: &str) {
    if let Some(Inline::Str(last)) = out.last_mut() {
        last.push_str(text);
    } else {
        out.push(Inline::Str(text.to_owned()));
    }
}

/// Drop leading and trailing spaces and soft breaks.
pub(super) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let blank = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(blank) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| blank(inline)).count();
    inlines.drain(..leading);
    inlines
}
