//! Labels for link targets that are listed after the text.

use super::{Doc, blankline, cat, cr, nest, space, text};
use folio_core::model::{Attr, Inline, Target};
use std::collections::HashMap;

struct Reference {
    label: String,
    target: Target,
    attr: Attr,
}

/// The targets to list next, and the labels that were ever given out.
#[derive(Default)]
pub(crate) struct References {
    pending: Vec<Reference>,
    /// For the folded text of each label, its targets and their numbers.
    numbers: HashMap<String, Vec<(Target, Attr, usize)>>,
    last: usize,
}

impl References {
    /// The label for a link that reads `shown`: the text itself unless that
    /// is taken by another target or cannot be a label.
    pub(crate) fn label(&mut self, shown: &str, target: &Target, attr: &Attr) -> String {
        let target = Target {
            url: target.url.replace(' ', "%20"),
            title: target.title.clone(),
        };
        if let Some(known) = self
            .pending
            .iter()
            .find(|reference| reference.target == target && reference.attr == *attr)
        {
            return known.label.clone();
        }
        let unusable = shown.is_empty() || shown.contains(['[', ']']);
        let targets = self.numbers.entry(shown.to_lowercase()).or_default();
        let known = targets
            .iter()
            .find(|(known, known_attr, _)| *known == target && known_attr == attr)
            .map(|(_, _, number)| *number);
        let label = match known {
            Some(0) => shown.to_owned(),
            Some(number) => format!("{shown}{number}"),
            None if targets.is_empty() && !unusable => {
                targets.push((target.clone(), attr.clone(), 0));
                shown.to_owned()
            }
            None => {
                self.last += 1;
                targets.push((target.clone(), attr.clone(), self.last));
                self.last.to_string()
            }
        };
        self.pending.push(Reference {
            label: label.clone(),
            target,
            attr: attr.clone(),
        });
        label
    }

    /// Whether there are no targets since the last call of [`Self::definitions`].
    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// `  [label]: url "title"` for each target since the last call, with
    /// `attributes` after it.
    pub(crate) fn definitions(
        &mut self,
        columns: Option<usize>,
        attributes: impl Fn(&Attr) -> Doc,
    ) -> Doc {
        const INDENT: usize = 2;
        let mut list = Doc::default();
        for reference in std::mem::take(&mut self.pending) {
            let label = text(&format!("[{}]:", reference.label));
            let overlong = columns.is_some_and(|columns| label.offset() + INDENT >= columns);
            let title = if reference.target.title.is_empty() {
                Doc::default()
            } else {
                cat![space(), format!("\"{}\"", reference.target.title)]
            };
            let attributes = attributes(&reference.attr);
            let attributes = if attributes.is_empty() {
                attributes
            } else {
                cat![space(), attributes]
            };
            let gap = if overlong {
                cr()
            } else if reference.target.url.is_empty() {
                Doc::default()
            } else {
                text(" ")
            };
            let definition = cat![label, gap, text(&reference.target.url), title];
            list.push(cat![
                "  ",
                nest(2 * INDENT, definition),
                nest(INDENT, attributes),
                cr()
            ]);
        }
        if list.is_empty() {
            list
        } else {
            cat![blankline(), list, blankline()]
        }
    }
}

/// Whether what follows a link would be read as part of a reference, so that
/// a label alone does not do.
pub(crate) fn continues_reference(following: &[Inline]) -> bool {
    let opens = |text: &str, marks: &[char]| text.starts_with(marks);
    match following {
        [Inline::Link(..) | Inline::Cite(..), ..] => true,
        [Inline::Str(text) | Inline::RawInline(_, text), ..] => opens(text, &['[', '(', ':']),
        [
            Inline::Space | Inline::SoftBreak,
            Inline::Link(..) | Inline::Cite(..),
            ..,
        ] => true,
        [
            Inline::Space | Inline::SoftBreak,
            Inline::Str(text) | Inline::RawInline(_, text),
            ..,
        ] => opens(text, &['[']),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::References;
    use folio_core::model::{Attr, Target};

    #[test]
    fn labels_are_unique_and_stay_with_their_target() {
        let mut references = References::default();
        let label = |references: &mut References, shown: &str, url: &str| {
            let target = Target {
                url: url.into(),
                title: String::new(),
            };
            references.label(shown, &target, &Attr::empty())
        };
        assert_eq!(label(&mut references, "a", "u"), "a");
        assert_eq!(label(&mut references, "A", "v"), "1");
        assert_eq!(label(&mut references, "b", "u"), "a");
        assert_eq!(label(&mut references, "", "w"), "2");
        assert_eq!(label(&mut references, "[x]", "x"), "3");
        assert!(!references.definitions(Some(72), |_| "".into()).is_empty());
        assert!(references.definitions(Some(72), |_| "".into()).is_empty());
        assert_eq!(label(&mut references, "a", "v"), "a1");
        assert_eq!(label(&mut references, "", "w"), "2");
        assert_eq!(label(&mut references, "a", "u"), "a");
    }
}
