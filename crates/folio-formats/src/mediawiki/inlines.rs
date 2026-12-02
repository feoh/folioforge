//! Inline sequence helpers that reproduce the pandoc-types builder rules the
//! MediaWiki reader relies on: concatenation merges adjacent text and spacing,
//! paragraphs trim surrounding spaces, and titles use `stringify`.
use folio_core::model::{Attr, Inline, QuoteType};

/// Append `next`, merging it with the current last inline like the builder's
/// `Inlines` semigroup.
pub(super) fn push(target: &mut Vec<Inline>, next: Inline) {
    let Some(last) = target.last_mut() else {
        target.push(next);
        return;
    };
    match (last, next) {
        (Inline::Space, Inline::Space) => {}
        (last @ Inline::Space, Inline::SoftBreak) => *last = Inline::SoftBreak,
        (Inline::SoftBreak, Inline::Space | Inline::SoftBreak) => {}
        (last @ (Inline::Space | Inline::SoftBreak), Inline::LineBreak) => {
            *last = Inline::LineBreak;
        }
        (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
        (Inline::Str(left), Inline::Str(right)) => left.push_str(&right),
        (Inline::Emph(left), Inline::Emph(right))
        | (Inline::Underline(left), Inline::Underline(right))
        | (Inline::Strong(left), Inline::Strong(right))
        | (Inline::Subscript(left), Inline::Subscript(right))
        | (Inline::Superscript(left), Inline::Superscript(right))
        | (Inline::Strikeout(left), Inline::Strikeout(right)) => left.extend(right),
        (_, next) => target.push(next),
    }
}

pub(super) fn extend(target: &mut Vec<Inline>, next: Vec<Inline>) {
    for inline in next {
        push(target, inline);
    }
}

/// Remove leading and trailing `Space`/`SoftBreak` (the builder's `trimInlines`).
pub(super) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_space(inline)).count();
    inlines.drain(..leading);
    inlines
}

/// The builder's `text`: whitespace runs become `Space`, or `SoftBreak` when
/// they contain a newline.
pub(super) fn text(value: &str) -> Vec<Inline> {
    let mut output = Vec::new();
    let mut word = String::new();
    let mut spacing: Option<bool> = None;
    for ch in value.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if !word.is_empty() {
                output.push(Inline::Str(std::mem::take(&mut word)));
            }
            spacing = Some(spacing.unwrap_or(false) || ch == '\n');
        } else {
            if let Some(newline) = spacing.take() {
                output.push(if newline {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                });
            }
            word.push(ch);
        }
    }
    if !word.is_empty() {
        output.push(Inline::Str(word));
    }
    if let Some(newline) = spacing {
        output.push(if newline {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
    }
    output
}

/// Pandoc's `stringify`, used for link and image titles and identifiers.
pub(super) fn stringify(inlines: &[Inline]) -> String {
    let mut output = String::new();
    stringify_into(inlines, &mut output);
    output
}

fn stringify_into(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::Quoted(QuoteType::SingleQuote, children) => {
                output.push('\u{2018}');
                stringify_into(children, output);
                output.push('\u{2019}');
            }
            Inline::Quoted(QuoteType::DoubleQuote, children) => {
                output.push('\u{201c}');
                stringify_into(children, output);
                output.push('\u{201d}');
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Span(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Cite(_, children) => stringify_into(children, output),
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

/// The reader's `encode`: every `Str`/`Space` (at any depth) becomes inline
/// code, then adjacent top-level code spans with equal attributes merge.
pub(super) fn encode(inlines: Vec<Inline>) -> Vec<Inline> {
    let converted: Vec<Inline> = inlines.into_iter().map(str_to_code).collect();
    let mut output: Vec<Inline> = Vec::with_capacity(converted.len());
    for inline in converted {
        if let (Some(Inline::Code(left_attr, left)), Inline::Code(right_attr, right)) =
            (output.last_mut(), &inline)
        {
            if left_attr == right_attr {
                left.push_str(right);
                continue;
            }
        }
        output.push(inline);
    }
    output
}

fn str_to_code(inline: Inline) -> Inline {
    let deep = |children: Vec<Inline>| children.into_iter().map(str_to_code).collect();
    match inline {
        Inline::Str(text) => Inline::Code(Attr::empty(), text),
        Inline::Space => Inline::Code(Attr::empty(), " ".into()),
        Inline::Emph(children) => Inline::Emph(deep(children)),
        Inline::Underline(children) => Inline::Underline(deep(children)),
        Inline::Strong(children) => Inline::Strong(deep(children)),
        Inline::Strikeout(children) => Inline::Strikeout(deep(children)),
        Inline::Superscript(children) => Inline::Superscript(deep(children)),
        Inline::Subscript(children) => Inline::Subscript(deep(children)),
        Inline::SmallCaps(children) => Inline::SmallCaps(deep(children)),
        Inline::Quoted(kind, children) => Inline::Quoted(kind, deep(children)),
        Inline::Span(attr, children) => Inline::Span(attr, deep(children)),
        Inline::Link(attr, children, target) => Inline::Link(attr, deep(children), target),
        Inline::Image(attr, children, target) => Inline::Image(attr, deep(children), target),
        Inline::Cite(citations, children) => Inline::Cite(citations, deep(children)),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_merges_like_the_builder_semigroup() {
        let mut inlines = vec![Inline::Str("a".into())];
        push(&mut inlines, Inline::Str("b".into()));
        push(&mut inlines, Inline::Space);
        push(&mut inlines, Inline::SoftBreak);
        push(&mut inlines, Inline::LineBreak);
        push(&mut inlines, Inline::Space);
        push(&mut inlines, Inline::LineBreak);
        assert_eq!(
            inlines,
            vec![
                Inline::Str("ab".into()),
                Inline::LineBreak,
                Inline::LineBreak
            ]
        );
    }

    #[test]
    fn text_splits_words_and_newline_runs() {
        assert_eq!(
            text("a  b\n\nc "),
            vec![
                Inline::Str("a".into()),
                Inline::Space,
                Inline::Str("b".into()),
                Inline::SoftBreak,
                Inline::Str("c".into()),
                Inline::Space
            ]
        );
    }
}
