//! Djot attributes (`{#id .class key=value %comment%}`) and their merge rules.

use super::is_space;
use crate::repetition::Weigh;

/// An ordered djot attribute list, kept as key/value pairs the way the
/// reference library stores it: `class` values accumulate, any other
/// repeated key moves to the end with its newest value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Attr(pub(super) Vec<(String, String)>);

impl Attr {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn insert(&mut self, key: &str, value: String) {
        if key == "class" {
            if let Some((_, existing)) = self.0.iter_mut().find(|(k, _)| k == "class") {
                existing.push(' ');
                existing.push_str(&value);
                return;
            }
        } else {
            self.0.retain(|(k, _)| k != key);
        }
        self.0.push((key.to_owned(), value));
    }

    /// `self <> other`: entries of `other` are added after those of `self`.
    pub(super) fn merge(&mut self, other: &Attr) {
        for (key, value) in &other.0 {
            self.insert(key, value.clone());
        }
    }

    pub(super) fn identifier(&self) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == "id")
            .map(|(_, v)| v.as_str())
    }

    /// The pandoc-types view: identifier, classes, remaining pairs in order.
    pub(super) fn to_pandoc(&self) -> folio_core::model::Attr {
        let mut attr = folio_core::model::Attr::empty();
        for (key, value) in &self.0 {
            match key.as_str() {
                "id" => attr.identifier = value.clone(),
                "class" => attr
                    .classes
                    .extend(value.split_whitespace().map(str::to_owned)),
                _ => attr.key_values.push((key.clone(), value.clone())),
            }
        }
        attr
    }
}

impl Weigh for Attr {
    fn weigh(&self) -> usize {
        self.0.weigh()
            + self
                .0
                .iter()
                .filter(|(key, _)| key == "class")
                .map(|(_, value)| size_of::<String>() * value.split_whitespace().count())
                .sum::<usize>()
    }
}

/// Pandoc's way of adding djot attributes to an attribute that a converted
/// node already carries: a non-empty djot identifier wins, djot classes come
/// first and djot pairs come last.
pub(super) fn add_to(base: &mut folio_core::model::Attr, attr: &Attr) {
    let extra = attr.to_pandoc();
    if !extra.identifier.is_empty() {
        base.identifier = extra.identifier;
    }
    let mut classes = extra.classes;
    classes.append(&mut base.classes);
    base.classes = classes;
    base.key_values.extend(extra.key_values);
}

/// Result of scanning an attribute block.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Scan {
    /// Parsed; the index just after the closing `}`.
    Done(Attr, usize),
    /// The text ended before the closing `}` without a syntax error.
    Incomplete,
    Failed,
}

fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | ':') || !ch.is_ascii()
}

pub(super) fn is_key_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | ':')
}

/// Scan attributes starting at the `{` at `chars[start]`.
pub(super) fn scan(chars: &[char], start: usize) -> Scan {
    debug_assert_eq!(chars.get(start), Some(&'{'));
    let mut attr = Attr::default();
    let mut i = start + 1;
    loop {
        while i < chars.len() && is_space(chars[i]) {
            i += 1;
        }
        let Some(&ch) = chars.get(i) else {
            return Scan::Incomplete;
        };
        match ch {
            '}' => return Scan::Done(attr, i + 1),
            '.' | '#' => {
                let begin = i + 1;
                let mut end = begin;
                while end < chars.len() && is_name_char(chars[end]) {
                    end += 1;
                }
                if end == begin {
                    return if end == chars.len() {
                        Scan::Incomplete
                    } else {
                        Scan::Failed
                    };
                }
                let name: String = chars[begin..end].iter().collect();
                attr.insert(if ch == '.' { "class" } else { "id" }, name);
                i = end;
            }
            '%' => {
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return Scan::Incomplete,
                        Some('%') => {
                            i += 1;
                            break;
                        }
                        Some('}') => break,
                        Some(_) => i += 1,
                    }
                }
            }
            _ if is_key_char(ch) => {
                let begin = i;
                while i < chars.len() && is_key_char(chars[i]) {
                    i += 1;
                }
                let key: String = chars[begin..i].iter().collect();
                match chars.get(i) {
                    None => return Scan::Incomplete,
                    Some('=') => i += 1,
                    Some(_) => return Scan::Failed,
                }
                match chars.get(i) {
                    None => return Scan::Incomplete,
                    Some('"') => {
                        i += 1;
                        let mut value = String::new();
                        loop {
                            match chars.get(i) {
                                None => return Scan::Incomplete,
                                Some('"') => {
                                    i += 1;
                                    break;
                                }
                                Some('\\') => match chars.get(i + 1) {
                                    None => return Scan::Incomplete,
                                    Some(&escaped) => {
                                        value.push(escaped);
                                        i += 2;
                                    }
                                },
                                Some(&other) => {
                                    value.push(other);
                                    i += 1;
                                }
                            }
                        }
                        attr.insert(&key, value);
                    }
                    Some(&first) if is_key_char(first) => {
                        let begin = i;
                        while i < chars.len() && is_key_char(chars[i]) {
                            i += 1;
                        }
                        attr.insert(&key, chars[begin..i].iter().collect());
                    }
                    Some(_) => return Scan::Failed,
                }
            }
            _ => return Scan::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Scan {
        let chars: Vec<char> = text.chars().collect();
        scan(&chars, 0)
    }

    #[test]
    fn repeated_keys_move_to_the_end_and_classes_accumulate() {
        let Scan::Done(attr, end) = run("{k1=1 k2=2 k1=3 .a .b #x #y} tail") else {
            panic!("attribute did not parse");
        };
        assert_eq!(end, 28);
        assert_eq!(
            attr.0,
            vec![
                ("k2".to_owned(), "2".to_owned()),
                ("k1".to_owned(), "3".to_owned()),
                ("class".to_owned(), "a b".to_owned()),
                ("id".to_owned(), "y".to_owned()),
            ]
        );
    }

    #[test]
    fn bare_values_stop_at_non_key_characters() {
        let Scan::Done(attr, _) = run("{c=bare_-:.x}") else {
            panic!("attribute did not parse");
        };
        assert_eq!(attr.to_pandoc().classes, vec!["x".to_owned()]);
        assert_eq!(run("{c=bare_-:.%x}"), Scan::Failed);
        assert_eq!(run("{b='s'}"), Scan::Failed);
        assert_eq!(run("{.a\n"), Scan::Incomplete);
    }
}
