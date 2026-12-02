//! Inline sequence building with the concatenation rules of Pandoc's
//! `Inlines` monoid, which the reference reader relies on: adjacent `Str`s
//! merge, adjacent spaces collapse, and adjacent `Emph`/`Strong` merge their
//! contents (without re-merging inside).
use folio_core::model::{Inline, QuoteType};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inlines(pub(super) Vec<Inline>);

impl Inlines {
    pub(super) fn new() -> Self {
        Self(Vec::new())
    }

    pub(super) fn one(inline: Inline) -> Self {
        Self(vec![inline])
    }

    pub(super) fn str(text: impl Into<String>) -> Self {
        Self::one(Inline::Str(text.into()))
    }

    pub(super) fn space() -> Self {
        Self::one(Inline::Space)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Append one inline, melding it with the current last element.
    pub(super) fn push(&mut self, inline: Inline) {
        let Some(last) = self.0.pop() else {
            self.0.push(inline);
            return;
        };
        match (last, inline) {
            (Inline::Space, Inline::Space) => self.0.push(Inline::Space),
            (Inline::Space, Inline::SoftBreak) | (Inline::SoftBreak, Inline::Space) => {
                self.0.push(Inline::SoftBreak)
            }
            (Inline::SoftBreak, Inline::SoftBreak) => self.0.push(Inline::SoftBreak),
            (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {
                self.0.push(Inline::LineBreak)
            }
            (Inline::Str(mut left), Inline::Str(right)) => {
                left.push_str(&right);
                self.0.push(Inline::Str(left));
            }
            (Inline::Emph(mut left), Inline::Emph(right)) => {
                left.extend(right);
                self.0.push(Inline::Emph(left));
            }
            (Inline::Strong(mut left), Inline::Strong(right)) => {
                left.extend(right);
                self.0.push(Inline::Strong(left));
            }
            (last, inline) => {
                self.0.push(last);
                self.0.push(inline);
            }
        }
    }

    /// Pandoc's `<>`: only the junction of the two sequences is melded.
    pub(super) fn append(&mut self, other: Inlines) {
        let mut rest = other.0.into_iter();
        if let Some(first) = rest.next() {
            self.push(first);
        }
        self.0.extend(rest);
    }

    pub(super) fn into_vec(self) -> Vec<Inline> {
        self.0
    }
}

/// Pandoc's `text` builder for one source line: whitespace runs become
/// `Space`, everything else `Str`.
pub(super) fn text(line: &str) -> Inlines {
    let mut out = Inlines::new();
    let mut word = String::new();
    let mut pending_space = false;
    for ch in line.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if !word.is_empty() {
                out.push(Inline::Str(std::mem::take(&mut word)));
            }
            pending_space = true;
        } else {
            if pending_space && !out.is_empty() {
                out.push(Inline::Space);
            }
            pending_space = false;
            word.push(ch);
        }
    }
    if !word.is_empty() {
        out.push(Inline::Str(word));
    }
    out
}

/// Pandoc's `stringify`, used where the reference renders inline macros
/// into literal text (`Dl`, `Bd -literal`).
pub(super) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    stringify_into(inlines, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push('\n'),
            Inline::Quoted(kind, content) => {
                let (open, close) = match kind {
                    QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
                    QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
                };
                out.push(open);
                stringify_into(content, out);
                out.push(close);
            }
            Inline::Emph(content)
            | Inline::Underline(content)
            | Inline::Strong(content)
            | Inline::Strikeout(content)
            | Inline::Superscript(content)
            | Inline::Subscript(content)
            | Inline::SmallCaps(content)
            | Inline::Cite(_, content)
            | Inline::Link(_, content, _)
            | Inline::Image(_, content, _)
            | Inline::Span(_, content) => stringify_into(content, out),
            Inline::RawInline(..) | Inline::Note(_) => {}
        }
    }
}
