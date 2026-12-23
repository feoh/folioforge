//! Joining inlines with the reference builder's rules.
use folio_core::model::{Attr, Inline, QuoteType};

/// Adjacent strings and like emphasis merge, and runs of spaces collapse.
#[derive(Debug, Default)]
pub(super) struct Inlines(pub(super) Vec<Inline>);

impl Inlines {
    pub(super) fn push(&mut self, inline: Inline) {
        use Inline::{
            Emph, LineBreak, SoftBreak, Space, Str, Strikeout, Strong, Subscript, Superscript,
            Underline,
        };
        let Some(last) = self.0.pop() else {
            self.0.push(inline);
            return;
        };
        match (last, inline) {
            (Space, Space) => self.0.push(Space),
            (Space | SoftBreak, SoftBreak) | (SoftBreak, Space) => self.0.push(SoftBreak),
            (Space | SoftBreak, LineBreak) | (LineBreak, Space | SoftBreak) => {
                self.0.push(LineBreak);
            }
            (Str(mut left), Str(right)) => {
                left.push_str(&right);
                self.0.push(Str(left));
            }
            (Emph(left), Emph(right)) => self.0.push(Emph(meld(left, right))),
            (Strong(left), Strong(right)) => self.0.push(Strong(meld(left, right))),
            (Underline(left), Underline(right)) => self.0.push(Underline(meld(left, right))),
            (Subscript(left), Subscript(right)) => self.0.push(Subscript(meld(left, right))),
            (Superscript(left), Superscript(right)) => {
                self.0.push(Superscript(meld(left, right)));
            }
            (Strikeout(left), Strikeout(right)) => self.0.push(Strikeout(meld(left, right))),
            (last, inline) => {
                self.0.push(last);
                self.0.push(inline);
            }
        }
    }

    pub(super) fn text(&mut self, text: &str) {
        if !text.is_empty() {
            self.push(Inline::Str(text.to_owned()));
        }
    }

    /// Append a sequence, merging only at the junction.
    pub(super) fn append(&mut self, inlines: Vec<Inline>) {
        let mut inlines = inlines.into_iter();
        if let Some(first) = inlines.next() {
            self.push(first);
            self.0.extend(inlines);
        }
    }

    pub(super) fn trimmed(self) -> Vec<Inline> {
        trim(self.0)
    }
}

fn meld(left: Vec<Inline>, right: Vec<Inline>) -> Vec<Inline> {
    let mut joined = left;
    joined.extend(right);
    joined
}

fn is_space(inline: &Inline) -> bool {
    matches!(inline, Inline::Space | Inline::SoftBreak)
}

pub(super) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_space(inline)).count();
    inlines.drain(..leading);
    inlines
}

/// Wrap the inlines, keeping a leading and a trailing space outside.
pub(super) fn extract_spaces(
    wrap: impl FnOnce(Vec<Inline>) -> Inline,
    inlines: Vec<Inline>,
) -> Vec<Inline> {
    let space = |inline: Option<&Inline>| inline.filter(|inline| is_space(inline)).cloned();
    let (left, right) = (space(inlines.first()), space(inlines.last()));
    let mut wrapped = Inlines::default();
    wrapped.0.extend(left);
    wrapped.push(wrap(trim(inlines)));
    if let Some(right) = right {
        wrapped.push(right);
    }
    wrapped.0
}

pub(super) fn string(text: impl Into<String>) -> Inline {
    Inline::Str(text.into())
}

pub(super) fn class(name: &str) -> Attr {
    Attr {
        classes: vec![name.to_owned()],
        ..Attr::empty()
    }
}

pub(super) fn attributes(key_values: &[(&str, &str)]) -> Attr {
    Attr {
        key_values: key_values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        ..Attr::empty()
    }
}

/// Turn the text of `inlines` into code, keeping other elements around it.
pub(super) fn typewriter(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut code = String::new();
    typewriter_run(inlines, &mut code, &mut out);
    flush_code(&mut code, &mut out);
    out
}

fn flush_code(code: &mut String, out: &mut Vec<Inline>) {
    if !code.is_empty() {
        out.push(Inline::Code(Attr::empty(), std::mem::take(code)));
    }
}

fn typewriter_run(inlines: Vec<Inline>, code: &mut String, out: &mut Vec<Inline>) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => code.push_str(&text),
            Inline::Space | Inline::SoftBreak => code.push(' '),
            Inline::Quoted(kind, children) => {
                let (open, close) = match kind {
                    QuoteType::DoubleQuote => ('“', '”'),
                    QuoteType::SingleQuote => ('‘', '’'),
                };
                code.push(open);
                code.push_str(&crate::layout::blocks::stringify(&children));
                code.push(close);
            }
            other => {
                flush_code(code, out);
                out.push(typewriter_inside(other));
            }
        }
    }
}

fn typewriter_inside(inline: Inline) -> Inline {
    match inline {
        Inline::Emph(children) => Inline::Emph(typewriter(children)),
        Inline::Underline(children) => Inline::Underline(typewriter(children)),
        Inline::Strong(children) => Inline::Strong(typewriter(children)),
        Inline::Strikeout(children) => Inline::Strikeout(typewriter(children)),
        Inline::Superscript(children) => Inline::Superscript(typewriter(children)),
        Inline::Subscript(children) => Inline::Subscript(typewriter(children)),
        Inline::SmallCaps(children) => Inline::SmallCaps(typewriter(children)),
        Inline::Cite(mut citations, children) => {
            for citation in &mut citations {
                citation.prefix = typewriter(std::mem::take(&mut citation.prefix));
                citation.suffix = typewriter(std::mem::take(&mut citation.suffix));
            }
            Inline::Cite(citations, children)
        }
        Inline::Link(attr, children, target) => Inline::Link(attr, typewriter(children), target),
        Inline::Image(attr, children, target) => {
            Inline::Image(attr, typewriter(children), target)
        }
        Inline::Span(attr, children) => Inline::Span(attr, typewriter(children)),
        Inline::Note(blocks) => Inline::Note(
            blocks
                .into_iter()
                .map(super::blocks::typewriter_block)
                .collect(),
        ),
        other => other,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Case {
    Upper,
    Lower,
    Title,
}

pub(super) fn change_case(inlines: &mut [Inline], case: Case) {
    for (index, inline) in inlines.iter_mut().enumerate() {
        match inline {
            Inline::Str(text) => {
                *text = match case {
                    Case::Upper => text.to_uppercase(),
                    Case::Lower => text.to_lowercase(),
                    Case::Title if index == 0 => {
                        let mut chars = text.chars();
                        chars.next().map_or(String::new(), |first| {
                            first.to_uppercase().chain(chars).collect()
                        })
                    }
                    Case::Title => continue,
                }
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Link(_, children, _)
            | Inline::Span(_, children) => change_case(children, case),
            _ => {}
        }
    }
}

pub(super) fn quoted(double: bool, inlines: Vec<Inline>) -> Inline {
    Inline::Quoted(
        if double {
            QuoteType::DoubleQuote
        } else {
            QuoteType::SingleQuote
        },
        inlines,
    )
}
