//! Inline sequences with the concatenation rules of pandoc-types' `Inlines`
//! builder, which the reference TikiWiki reader relies on: adjacent `Str`
//! values join, runs of spaces collapse, and adjacent same-kind emphasis
//! containers concatenate their children without re-melding them.
use folio_core::model::Inline;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inlines(pub(super) Vec<Inline>);

impl Inlines {
    pub(super) fn one(inline: Inline) -> Self {
        Self(vec![inline])
    }

    pub(super) fn str(text: impl Into<String>) -> Self {
        Self::one(Inline::Str(text.into()))
    }

    pub(super) fn space() -> Self {
        Self::one(Inline::Space)
    }

    pub(super) fn is_space(&self) -> bool {
        self.0.as_slice() == [Inline::Space]
    }

    /// `B.text`: split on ASCII whitespace runs; a run containing a newline is
    /// a `SoftBreak`, any other run a `Space`. No melding inside the text.
    pub(super) fn text(text: &str) -> Self {
        let mut out = Vec::new();
        let mut word = String::new();
        let mut gap: Option<bool> = None;
        for ch in text.chars() {
            if matches!(ch, ' ' | '\t' | '\r' | '\n') {
                if !word.is_empty() {
                    out.push(Inline::Str(std::mem::take(&mut word)));
                }
                let newline = matches!(ch, '\r' | '\n');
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
        Self(out)
    }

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

    pub(super) fn concat(parts: impl IntoIterator<Item = Inlines>) -> Self {
        let mut out = Self::default();
        for part in parts {
            out.append(part);
        }
        out
    }

    /// `B.trimInlines`: drop leading and trailing spaces and soft breaks
    /// (hard line breaks are kept).
    pub(super) fn trimmed(self) -> Self {
        let is_break = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
        let mut inlines = self.0;
        let end = inlines
            .iter()
            .rposition(|inline| !is_break(inline))
            .map_or(0, |index| index + 1);
        inlines.truncate(end);
        let start = inlines
            .iter()
            .position(|inline| !is_break(inline))
            .unwrap_or(inlines.len());
        inlines.drain(..start);
        Self(inlines)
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
