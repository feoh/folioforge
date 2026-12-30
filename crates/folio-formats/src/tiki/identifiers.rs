//! Heading identifiers for the `auto_identifiers`, `gfm_auto_identifiers`
//! and `ascii_identifiers` reader extensions.
use super::categories::{LATER, LETTER, MARK, NUMBER};
use super::nfd_ascii::NFD_ASCII;
use folio_core::model::Inline;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct IdentifierOptions {
    pub(crate) auto: bool,
    pub(crate) gfm: bool,
    pub(crate) ascii: bool,
}

/// Identifiers already used in the document, with Pandoc's `-N` suffixing.
#[derive(Debug, Default)]
pub(crate) struct IdentifierRegistry {
    used: HashSet<String>,
    /// Per base, the first suffix not yet known to be used.
    next: HashMap<String, u32>,
}

impl IdentifierRegistry {
    /// Marks an explicit identifier as used. Returns whether it was free.
    pub(crate) fn reserve(&mut self, identifier: &str) -> bool {
        self.used.insert(identifier.to_owned())
    }

    /// Returns the identifier for a heading without an explicit one, or an
    /// empty string when automatic identifiers are disabled.
    pub(crate) fn register(&mut self, options: IdentifierOptions, inlines: &[Inline]) -> String {
        if !options.auto {
            return String::new();
        }
        let mut base = inline_list_to_identifier(options, inlines);
        if base.is_empty() {
            base = "section".to_owned();
        }
        let identifier = if self.used.contains(&base) {
            let next = self.next.entry(base.clone()).or_insert(1);
            let free = (*next..=60000)
                .map(|number| (number, format!("{base}-{number}")))
                .find(|(_, candidate)| !self.used.contains(candidate));
            *next = free.as_ref().map_or(60001, |(number, _)| *number);
            free.map_or(base, |(_, candidate)| candidate)
        } else {
            base
        };
        self.used.insert(identifier.clone());
        identifier
    }
}

/// Names in use, which finds a free `-N` suffix without trying them all again
/// for every repeated name.
#[derive(Debug, Default)]
pub(crate) struct UniqueNames {
    used: HashSet<String>,
    /// Per base, the suffix below which all are used.
    next: HashMap<String, usize>,
}

impl UniqueNames {
    /// Marks a name as used, and says whether it was free.
    pub(crate) fn insert(&mut self, name: &str) -> bool {
        self.used.insert(name.to_owned())
    }

    pub(crate) fn remove(&mut self, name: &str) {
        if self.used.remove(name)
            && let Some((base, suffix)) = name.rsplit_once('-')
            && let Some(next) = self.next.get_mut(base)
            && let Ok(suffix) = suffix.parse::<usize>()
        {
            *next = suffix.clamp(1, *next);
        }
    }

    /// Takes `base` itself, or else its first free variant.
    pub(crate) fn unique(&mut self, base: &str) -> String {
        if self.insert(base) {
            return base.to_owned();
        }
        let mut suffix = self.next.get(base).copied().unwrap_or(1);
        loop {
            let candidate = format!("{base}-{suffix}");
            suffix += 1;
            if self.insert(&candidate) {
                self.next.insert(base.to_owned(), suffix);
                return candidate;
            }
        }
    }
}

/// Pandoc's `inlineListToIdentifier`, before the `section` fallback and
/// `-N` uniqueness suffixes.
pub(crate) fn inline_list_to_identifier(options: IdentifierOptions, inlines: &[Inline]) -> String {
    let mut text = String::new();
    stringify(inlines, &mut text);
    // GitHub spells emoji by their names, which also are ASCII.
    let text = if options.gfm || options.ascii {
        crate::common::emoji::spell_aliases(&text)
    } else {
        text.into()
    };
    let lowered = text.to_lowercase();
    let allowed = |ch: char| {
        is_letter(ch)
            || in_ranges(NUMBER, ch)
            || ch == '_'
            || ch == '-'
            || haskell_is_space(ch)
            || if options.gfm {
                is_mark(ch) || is_connector_punctuation(ch)
            } else {
                ch == '.'
            }
    };
    let filtered: String = lowered.chars().filter(|ch| allowed(*ch)).collect();
    let ident = if options.gfm {
        filtered
            .chars()
            .map(|ch| if haskell_is_space(ch) { '-' } else { ch })
            .collect()
    } else {
        filtered
            .split(haskell_is_space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    };
    let ident = if options.ascii {
        ident.chars().filter_map(ascii_residue).collect()
    } else {
        ident
    };
    if options.gfm {
        ident
    } else {
        ident
            .trim_start_matches(|ch: char| !is_letter(ch))
            .to_owned()
    }
}

/// General category Pc, which GitHub-style identifiers keep.
fn is_connector_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '_' | '\u{203f}' | '\u{2040}' | '\u{2054}' | '\u{fe33}' | '\u{fe34}' | '\u{fe4d}'
            ..='\u{fe4f}' | '\u{ff3f}'
    )
}

/// Haskell's `isAlpha`: general category L*.
pub(crate) fn is_letter(ch: char) -> bool {
    in_ranges(LETTER, ch)
}

/// Haskell's `isAlphaNum`: general categories L* and N*.
pub(crate) fn is_alpha_num(ch: char) -> bool {
    if ch.is_ascii() {
        return ch.is_ascii_alphanumeric();
    }
    in_ranges(LETTER, ch) || in_ranges(NUMBER, ch)
}

/// A letter, number or mark that Unicode has only since the version whose
/// categories the other functions here follow.
pub(crate) fn is_later_letter(ch: char) -> bool {
    in_ranges(LATER, ch)
}

/// Unicode combining-mark categories M*.
pub(crate) fn is_mark(ch: char) -> bool {
    !ch.is_ascii() && in_ranges(MARK, ch)
}

fn in_ranges(ranges: &[(char, char)], ch: char) -> bool {
    ranges
        .binary_search_by(|(start, end)| {
            if *end < ch {
                std::cmp::Ordering::Less
            } else if *start > ch {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The ASCII character that is left of a character without its marks.
pub(crate) fn ascii_residue(ch: char) -> Option<char> {
    if ch.is_ascii() {
        return Some(ch);
    }
    NFD_ASCII
        .binary_search_by_key(&ch, |(from, _)| *from)
        .ok()
        .map(|index| NFD_ASCII[index].1)
}

/// Pandoc's `stringify`: the text of every nested inline in document order.
fn stringify(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(text) | Inline::Code(_, text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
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

/// Haskell's `Data.Char.isSpace`.
pub(crate) fn haskell_is_space(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

#[cfg(test)]
mod tests {
    use super::UniqueNames;

    #[test]
    fn a_free_suffix_is_the_lowest_one_even_after_names_are_removed() {
        let mut names = UniqueNames::default();
        assert!(names.insert("a-2"));
        let made = [(); 4].map(|()| names.unique("a"));
        assert_eq!(made, ["a", "a-1", "a-3", "a-4"]);
        names.remove("a-3");
        names.remove("a-9");
        assert_eq!(names.unique("a"), "a-3");
        assert_eq!(names.unique("a"), "a-5");
        names.remove("a");
        assert_eq!(names.unique("a"), "a");
    }
}
