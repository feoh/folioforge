//! pandoc-types builder semantics used by the txt2tags reader.
//!
//! Inline sequences meld at their boundary exactly like the `Inlines`
//! monoid: adjacent `Str`s join, space runs collapse, and adjacent
//! `Emph`/`Strong`/`Strikeout`/`Subscript`/`Superscript` merge their
//! children by plain concatenation. `Underline` never merges.
use folio_core::model::{Block, Inline};

pub(super) type Inlines = Vec<Inline>;

/// `xs <> ys` for `Inlines`.
pub(super) fn append(target: &mut Inlines, items: Inlines) {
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
            (Inline::Strikeout(mut left), Inline::Strikeout(right)) => {
                left.extend(right);
                target.push(Inline::Strikeout(left));
            }
            (Inline::Subscript(mut left), Inline::Subscript(right)) => {
                left.extend(right);
                target.push(Inline::Subscript(left));
            }
            (Inline::Superscript(mut left), Inline::Superscript(right)) => {
                left.extend(right);
                target.push(Inline::Superscript(left));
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

/// `Builder.text`: split on spaces, tabs and newlines; a white-space run
/// containing a newline becomes `SoftBreak`, any other run `Space`.
pub(super) fn text(source: &str) -> Inlines {
    let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r');
    let mut out = Vec::new();
    let mut word = String::new();
    let mut gap: Option<bool> = None;
    for ch in source.chars() {
        if is_space(ch) {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            let newline = matches!(ch, '\n' | '\r');
            gap = Some(gap.unwrap_or(false) || newline);
        } else {
            if let Some(newline) = gap.take() {
                out.push(if newline {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                });
            }
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    if let Some(newline) = gap {
        out.push(if newline {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
    }
    out
}

/// `Builder.plain`: empty content produces no block.
pub(super) fn plain(inlines: Inlines) -> Vec<Block> {
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

/// Pandoc's `compactify`: make the final item's trailing `Para` a `Plain`
/// when no other item has a `Para`; if other `Para`s exist, turn every
/// item's top-level `Plain` into `Para`.
pub(super) fn compactify(mut items: Vec<Vec<Block>>) -> Vec<Vec<Block>> {
    let Some((last, others)) = items.split_last() else {
        return items;
    };
    let is_para = |block: &Block| matches!(block, Block::Para(_));
    if let Some(Block::Para(_)) = last.last()
        && !last[..last.len() - 1].iter().any(is_para)
        && !others.iter().flatten().any(is_para)
    {
        let final_item = items.last_mut().expect("non-empty");
        if let Some(Block::Para(inlines)) = final_item.pop() {
            final_item.push(Block::Plain(inlines));
        }
        return items;
    }
    if !items.iter().flatten().any(is_para) {
        return items;
    }
    for item in &mut items {
        for block in item.iter_mut() {
            if let Block::Plain(inlines) = block {
                *block = Block::Para(std::mem::take(inlines));
            }
        }
    }
    items
}

pub(super) type DefinitionItem = (Inlines, Vec<Vec<Block>>);

/// Pandoc's `compactifyDL`: the last definition of the last item ends in a
/// `Plain` instead of a `Para` when it holds no other `Para`.
pub(super) fn compactify_dl(mut items: Vec<DefinitionItem>) -> Vec<DefinitionItem> {
    if let Some((_, definitions)) = items.last_mut()
        && let Some(definition) = definitions.last_mut()
        && let Some((Block::Para(_), rest)) = definition.split_last()
        && !rest.iter().any(|block| matches!(block, Block::Para(_)))
        && let Some(Block::Para(inlines)) = definition.pop()
    {
        definition.push(Block::Plain(inlines));
    }
    items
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
        append(&mut out, vec![Inline::SoftBreak, s("b")]);
        append(&mut out, vec![s("c")]);
        assert_eq!(out, [s("a"), Inline::SoftBreak, s("bc")]);
        let mut strike = vec![Inline::Strikeout(vec![s("x")])];
        append(&mut strike, vec![Inline::Strikeout(vec![s("y")])]);
        assert_eq!(strike, [Inline::Strikeout(vec![s("x"), s("y")])]);
        let mut under = vec![Inline::Underline(vec![s("x")])];
        append(&mut under, vec![Inline::Underline(vec![s("y")])]);
        assert_eq!(under.len(), 2);
    }

    #[test]
    fn text_splits_like_builder_text() {
        assert_eq!(
            text(" a  b\n c\t"),
            [
                Inline::Space,
                s("a"),
                Inline::Space,
                s("b"),
                Inline::SoftBreak,
                s("c"),
                Inline::Space
            ]
        );
        assert!(text("").is_empty());
    }

    #[test]
    fn compactify_follows_pandoc_rules() {
        let para = |text: &str| Block::Para(vec![s(text)]);
        let plain = |text: &str| Block::Plain(vec![s(text)]);
        assert_eq!(
            compactify(vec![vec![plain("a")], vec![para("b")]]),
            [vec![plain("a")], vec![plain("b")]]
        );
        assert_eq!(
            compactify(vec![vec![plain("a")], vec![para("b")], vec![para("c")]]),
            [vec![para("a")], vec![para("b")], vec![para("c")]]
        );
        assert_eq!(
            compactify_dl(vec![
                (vec![s("a")], vec![vec![para("x")]]),
                (vec![s("b")], vec![vec![para("y")]])
            ]),
            [
                (vec![s("a")], vec![vec![para("x")]]),
                (vec![s("b")], vec![vec![plain("y")]])
            ]
        );
        let two = vec![(vec![s("b")], vec![vec![para("y"), para("z")]])];
        assert_eq!(compactify_dl(two.clone()), two);
    }
}
