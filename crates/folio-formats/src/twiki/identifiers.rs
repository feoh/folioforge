//! Heading identifiers (Pandoc's `registerHeader` / `uniqueIdent`).
//!
//! The set of used identifiers is parser state: it is rolled back together
//! with the input position when the grammar backtracks, and TWiki's
//! `<noautolink>` restores it wholesale, exactly as the reference does.
use crate::tiki::{IdentifierOptions, inline_list_to_identifier};
use folio_core::model::Inline;
use std::collections::HashSet;

pub(super) struct Identifiers {
    options: IdentifierOptions,
    used: HashSet<String>,
    order: Vec<String>,
}

impl Identifiers {
    pub(super) fn new(options: IdentifierOptions) -> Self {
        Self {
            options,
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
        if !self.options.auto {
            return String::new();
        }
        let mut base = inline_list_to_identifier(self.options, content);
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

    fn options(auto: bool, gfm: bool) -> IdentifierOptions {
        IdentifierOptions {
            auto,
            gfm,
            ascii: false,
        }
    }

    #[test]
    fn identifiers_are_unique_and_fall_back_to_section() {
        let mut ids = Identifiers::new(options(true, false));
        assert_eq!(ids.register(&words("Foo.Bar a--b")), "foo.bar-a--b");
        assert_eq!(ids.register(&words("123")), "section");
        assert_eq!(ids.register(&words("Section")), "section-1");
        assert_eq!(ids.register(&words("-_.x")), "x");
        let mut gfm = Identifiers::new(options(true, true));
        assert_eq!(gfm.register(&words("Foo.Bar -_.x")), "foobar--_x");
        assert_eq!(gfm.register(&words("123")), "123");
        let mut off = Identifiers::new(options(false, false));
        assert_eq!(off.register(&words("Anything")), "");
        assert_eq!(off.len(), 0);
    }

    #[test]
    fn truncation_forgets_rolled_back_identifiers() {
        let mut ids = Identifiers::new(options(true, false));
        ids.register(&words("A"));
        let mark = ids.len();
        assert_eq!(ids.register(&words("B")), "b");
        ids.truncate(mark);
        assert_eq!(ids.register(&words("B")), "b");
    }
}
