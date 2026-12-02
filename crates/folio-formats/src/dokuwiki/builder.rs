//! Inline sequence construction with pandoc-types' `Inlines` monoid rules.
//!
//! Pandoc's DokuWiki reader concatenates `Inlines` values; at every boundary
//! adjacent strings, spaces, breaks and same-kind emphasis are melded. The
//! reader only reproduces the reference AST if it melds at exactly the same
//! boundaries, so every concatenation goes through [`Inlines::append`].
use folio_core::model::{Block, Inline, QuoteType};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inlines(pub(super) Vec<Inline>);

impl Inlines {
    pub(super) fn one(inline: Inline) -> Self {
        Self(vec![inline])
    }

    pub(super) fn str(text: impl Into<String>) -> Self {
        Self::one(Inline::Str(text.into()))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `xs <> ys`: only the last element of `self` and the first of `other`
    /// can meld; the rest of `other` is appended unchanged.
    pub(super) fn append(&mut self, other: Inlines) {
        let mut rest = other.0.into_iter();
        let Some(first) = rest.next() else {
            return;
        };
        match self.0.pop() {
            None => self.0.push(first),
            Some(last) => self.0.extend(meld(last, first)),
        }
        self.0.extend(rest);
    }

    /// `trimInlines`: drop leading and trailing `Space`/`SoftBreak`.
    pub(super) fn trimmed(mut self) -> Self {
        while matches!(self.0.last(), Some(Inline::Space | Inline::SoftBreak)) {
            self.0.pop();
        }
        let leading = self
            .0
            .iter()
            .take_while(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
            .count();
        self.0.drain(..leading);
        self
    }
}

fn meld(left: Inline, right: Inline) -> Vec<Inline> {
    use Inline::*;
    match (left, right) {
        (Space, Space) => vec![Space],
        (Space, SoftBreak) | (SoftBreak, Space) | (SoftBreak, SoftBreak) => vec![SoftBreak],
        (Space | SoftBreak, LineBreak) | (LineBreak, Space | SoftBreak) => vec![LineBreak],
        (Str(mut a), Str(b)) => {
            a.push_str(&b);
            vec![Str(a)]
        }
        (Emph(mut a), Emph(b)) => {
            a.extend(b);
            vec![Emph(a)]
        }
        (Underline(mut a), Underline(b)) => {
            a.extend(b);
            vec![Underline(a)]
        }
        (Strong(mut a), Strong(b)) => {
            a.extend(b);
            vec![Strong(a)]
        }
        (Subscript(mut a), Subscript(b)) => {
            a.extend(b);
            vec![Subscript(a)]
        }
        (Superscript(mut a), Superscript(b)) => {
            a.extend(b);
            vec![Superscript(a)]
        }
        (Strikeout(mut a), Strikeout(b)) => {
            a.extend(b);
            vec![Strikeout(a)]
        }
        (left, right) => vec![left, right],
    }
}

/// `Text.Pandoc.Builder.text`: runs of ASCII whitespace become `Space`, or
/// `SoftBreak` when they contain a line ending; everything else is `Str`.
pub(super) fn text(source: &str) -> Inlines {
    fn is_space(ch: char) -> bool {
        matches!(ch, ' ' | '\t' | '\r' | '\n')
    }
    let mut output = Vec::new();
    let mut chars = source.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let space = is_space(ch);
        let mut end = start + ch.len_utf8();
        let mut newline = matches!(ch, '\r' | '\n');
        while let Some(&(index, next)) = chars.peek() {
            if is_space(next) != space {
                break;
            }
            newline |= matches!(next, '\r' | '\n');
            end = index + next.len_utf8();
            chars.next();
        }
        output.push(if !space {
            Inline::Str(source[start..end].to_owned())
        } else if newline {
            Inline::SoftBreak
        } else {
            Inline::Space
        });
    }
    Inlines(output)
}

/// `Text.Pandoc.Shared.stringify`: plain text of inlines, with notes removed
/// and quotes rendered as curly quotation marks.
pub(super) fn stringify(inlines: &[Inline], output: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                output.push_str(text)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => output.push(' '),
            Inline::Quoted(kind, inner) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
                    QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
                };
                output.push(open);
                stringify(inner, output);
                output.push(close);
            }
            Inline::Emph(inner)
            | Inline::Underline(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::SmallCaps(inner)
            | Inline::Span(_, inner)
            | Inline::Link(_, inner, _)
            | Inline::Image(_, inner, _)
            | Inline::Cite(_, inner) => stringify(inner, output),
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

/// `B.plain`: an empty inline sequence produces no block.
pub(super) fn plain(inlines: Inlines) -> Option<Block> {
    (!inlines.is_empty()).then_some(Block::Plain(inlines.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_melds_only_at_the_boundary() {
        let mut left = Inlines(vec![Inline::Strong(vec![Inline::Str("a".into())])]);
        left.append(Inlines(vec![
            Inline::Strong(vec![Inline::Str("b".into())]),
            Inline::Space,
        ]));
        left.append(Inlines::one(Inline::LineBreak));
        assert_eq!(
            left.0,
            vec![
                Inline::Strong(vec![Inline::Str("a".into()), Inline::Str("b".into())]),
                Inline::LineBreak,
            ]
        );
    }

    #[test]
    fn text_splits_whitespace_runs_like_the_builder() {
        assert_eq!(
            text(" a  b\nc").0,
            vec![
                Inline::Space,
                Inline::Str("a".into()),
                Inline::Space,
                Inline::Str("b".into()),
                Inline::SoftBreak,
                Inline::Str("c".into()),
            ]
        );
        assert!(text("").is_empty());
    }
}
