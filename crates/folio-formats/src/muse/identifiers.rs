//! Heading identifiers (Pandoc's `registerHeader` / `uniqueIdent`).
//!
//! The set of used identifiers is parser state: it is rolled back with the
//! input position when the grammar backtracks. Explicit `#anchor` names are
//! recorded too, so later automatic identifiers avoid them.
use crate::tiki::identifiers::{IdentifierOptions, inline_list_to_identifier};
use folio_core::model::Inline;
use std::collections::{HashMap, HashSet};

pub(super) struct HeaderIdentifiers {
    options: IdentifierOptions,
    used: HashSet<String>,
    /// Newly inserted identifiers in insertion order, for rollback.
    inserted: Vec<String>,
    /// For repeated identifiers, the number up to which all are used.
    numbered: HashMap<String, u32>,
}

impl HeaderIdentifiers {
    pub(super) fn new(options: IdentifierOptions) -> Self {
        Self {
            options,
            used: HashSet::new(),
            inserted: Vec::new(),
            numbered: HashMap::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.inserted.len()
    }

    pub(super) fn truncate(&mut self, len: usize) {
        if self.inserted.len() > len {
            self.numbered.clear();
        }
        while self.inserted.len() > len {
            if let Some(identifier) = self.inserted.pop() {
                self.used.remove(&identifier);
            }
        }
    }

    fn insert(&mut self, identifier: &str) {
        if self.used.insert(identifier.to_owned()) {
            self.inserted.push(identifier.to_owned());
        }
    }

    /// The identifier for a heading with the given explicit anchor (possibly
    /// empty) and content. Footnote placeholders in the content count as
    /// their marker text, as when the reference evaluates the heading text
    /// without notes.
    pub(super) fn register(&mut self, anchor: &str, content: &[Inline]) -> String {
        if !anchor.is_empty() {
            self.insert(anchor);
            return anchor.to_owned();
        }
        if !self.options.auto {
            return String::new();
        }
        let mut base = inline_list_to_identifier(self.options, content);
        if base.is_empty() {
            base = "section".to_owned();
        }
        let identifier = if self.used.contains(&base) {
            let first = self.numbered.get(&base).map_or(1, |number| number + 1);
            let free = (first..=60000)
                .map(|number| (number, format!("{base}-{number}")))
                .find(|(_, candidate)| !self.used.contains(candidate));
            match free {
                Some((number, candidate)) => {
                    self.numbered.insert(base, number);
                    candidate
                }
                None => base,
            }
        } else {
            base
        };
        self.insert(&identifier);
        identifier
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_are_reserved_and_rollback_forgets_identifiers() {
        let mut ids = HeaderIdentifiers::new(IdentifierOptions {
            auto: true,
            gfm: false,
            ascii: false,
        });
        assert_eq!(ids.register("x", &[]), "x");
        let mark = ids.len();
        assert_eq!(ids.register("", &[Inline::Str("X".into())]), "x-1");
        ids.truncate(mark);
        assert_eq!(ids.register("", &[Inline::Str("X".into())]), "x-1");
        assert_eq!(ids.register("", &[]), "section");
    }
}
