//! Heading identifiers (Pandoc's `registerHeader` / `uniqueIdent`).
//!
//! The set of used identifiers is parser state: it is rolled back together
//! with the input position when the grammar backtracks, and TWiki's
//! `<noautolink>` restores it wholesale, exactly as the reference does.
use folio_core::model::Inline;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IdentifierStyle {
    /// `-auto_identifiers`: headings keep an empty identifier.
    Disabled,
    /// `auto_identifiers` (the TWiki default).
    Pandoc,
    /// `auto_identifiers+gfm_auto_identifiers`.
    Gfm,
}

pub(super) struct Identifiers {
    style: IdentifierStyle,
    used: HashSet<String>,
    order: Vec<String>,
}

impl Identifiers {
    pub(super) fn new(style: IdentifierStyle) -> Self {
        Self {
            style,
            used: HashSet::new(),
            order: Vec::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.order.len()
    }

    pub(super) fn truncate(&mut self, len: usize) {
        while self.order.len() > len {
            if let Some(identifier) = self.order.pop() {
                self.used.remove(&identifier);
            }
        }
    }

    /// Assign and record the identifier for a heading's content.
    pub(super) fn register(&mut self, content: &[Inline]) -> String {
        if self.style == IdentifierStyle::Disabled {
            return String::new();
        }
        let mut base = base_identifier(content, self.style);
        if base.is_empty() {
            base = "section".to_owned();
        }
        let mut identifier = base.clone();
        let mut counter = 1usize;
        while self.used.contains(&identifier) {
            identifier = format!("{base}-{counter}");
            counter += 1;
        }
        self.used.insert(identifier.clone());
        self.order.push(identifier.clone());
        identifier
    }
}

fn base_identifier(content: &[Inline], style: IdentifierStyle) -> String {
    let mut text = String::new();
    stringify(content, &mut text);
    let lower = text.to_lowercase();
    if style == IdentifierStyle::Gfm {
        return lower
            .chars()
            .map(|ch| if ch.is_whitespace() { '-' } else { ch })
            .filter(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
            .collect();
    }
    let filtered: String = lower
        .chars()
        .filter(|ch| ch.is_whitespace() || ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
        .collect();
    let joined = filtered.split_whitespace().collect::<Vec<_>>().join("-");
    joined
        .trim_start_matches(|ch: char| !ch.is_alphabetic())
        .to_owned()
}

/// Pandoc's `stringify` for the inline constructors the TWiki reader emits.
fn stringify(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => {
                out.push_str(text);
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::RawInline(format, text) if format == "html" && text.starts_with("<br") => {
                out.push(' ');
            }
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children)
            | Inline::Cite(_, children)
            | Inline::Link(_, children, _)
            | Inline::Image(_, children, _)
            | Inline::Span(_, children) => stringify(children, out),
            Inline::RawInline(_, _) | Inline::Note(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Inline> {
        let mut out = Vec::new();
        for (index, word) in text.split(' ').enumerate() {
            if index > 0 {
                out.push(Inline::Space);
            }
            out.push(Inline::Str(word.into()));
        }
        out
    }

    #[test]
    fn identifiers_are_unique_and_fall_back_to_section() {
        let mut ids = Identifiers::new(IdentifierStyle::Pandoc);
        assert_eq!(ids.register(&words("Foo.Bar a--b")), "foo.bar-a--b");
        assert_eq!(ids.register(&words("123")), "section");
        assert_eq!(ids.register(&words("Section")), "section-1");
        assert_eq!(ids.register(&words("-_.x")), "x");
        let mut gfm = Identifiers::new(IdentifierStyle::Gfm);
        assert_eq!(gfm.register(&words("Foo.Bar -_.x")), "foobar--_x");
        assert_eq!(gfm.register(&words("123")), "123");
        let mut off = Identifiers::new(IdentifierStyle::Disabled);
        assert_eq!(off.register(&words("Anything")), "");
        assert_eq!(off.len(), 0);
    }

    #[test]
    fn truncation_forgets_rolled_back_identifiers() {
        let mut ids = Identifiers::new(IdentifierStyle::Pandoc);
        ids.register(&words("A"));
        let mark = ids.len();
        assert_eq!(ids.register(&words("B")), "b");
        ids.truncate(mark);
        assert_eq!(ids.register(&words("B")), "b");
    }
}
