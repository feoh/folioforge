//! Personal and corporate names in BibTeX name lists.
//!
//! A name is `First von Last`, `von Last, First` or `von Last, Jr, First`;
//! a whole name in braces or the word `others` is a literal, and a name
//! starting with `key=value` parts uses BibLaTeX's extended name format.
//! The particle (`von`) is dropping unless the `useprefix` option is set, and
//! `juniorcomma` marks every name with `comma-suffix`.

use super::latex::stringify;
use folio_core::model::{Attr, Inline, MetaValue};
use std::collections::BTreeMap;

const NBSP: char = '\u{a0}';

#[derive(Default)]
struct Name {
    family: Option<String>,
    given: Option<String>,
    dropping_particle: Option<String>,
    non_dropping_particle: Option<String>,
    suffix: Option<String>,
    literal: Option<String>,
    comma_suffix: bool,
}

impl Name {
    fn into_meta(self) -> MetaValue {
        let mut map = BTreeMap::new();
        for (key, value) in [
            ("family", self.family),
            ("given", self.given),
            ("dropping-particle", self.dropping_particle),
            ("non-dropping-particle", self.non_dropping_particle),
            ("suffix", self.suffix),
            ("literal", self.literal),
        ] {
            if let Some(value) = value {
                map.insert(key.to_owned(), MetaValue::String(value));
            }
        }
        if self.comma_suffix {
            map.insert("comma-suffix".to_owned(), MetaValue::Bool(true));
        }
        MetaValue::Map(map)
    }
}

/// One name from a name list, as reference metadata.
pub(super) fn name(inlines: Vec<Inline>, options: &[(String, String)]) -> MetaValue {
    parse_name(inlines, options, true)
}

/// One name in plain text, whose initials stay together.
pub(super) fn plain_name(text: &str) -> MetaValue {
    parse_name(crate::csl::text_inlines(text), &[], false)
}

fn parse_name(
    inlines: Vec<Inline>,
    options: &[(String, String)],
    separate_initials: bool,
) -> MetaValue {
    match inlines.as_slice() {
        [Inline::Str(text)] if text == "others" => {
            return Name {
                literal: Some("others".into()),
                ..Name::default()
            }
            .into_meta();
        }
        [Inline::Span(attr, children)] if *attr == Attr::empty() => {
            return Name {
                literal: Some(stringify(children)),
                ..Name::default()
            }
            .into_meta();
        }
        [Inline::Str(text), ..] if text.contains('=') => return extended_name(inlines).into_meta(),
        _ => {}
    }
    let inlines = if separate_initials {
        split_initials(inlines)
    } else {
        inlines
    };
    let option_set = |key: &str| {
        options
            .iter()
            .find(|(name, _)| name == key)
            .is_some_and(|(_, value)| value == "true" || value.is_empty())
    };
    let use_prefix = option_set("useprefix");
    let pieces = split_str_when(inlines, |c| c == ',' || c == NBSP);
    let comma_parts: Vec<Vec<Vec<Inline>>> =
        split_when(pieces, |inline| *inline == Inline::Str(",".into()))
            .into_iter()
            .map(words)
            .collect();
    let (first, von_last, junior) = match comma_parts.as_slice() {
        [] => (Vec::new(), Vec::new(), Vec::new()),
        [first_von_last] => {
            let capitalized = first_von_last
                .iter()
                .take_while(|word| is_capitalized(word))
                .count();
            let (caps, rest) = first_von_last.split_at(capitalized);
            if rest.is_empty() && !caps.is_empty() {
                (
                    caps[..caps.len() - 1].to_vec(),
                    caps[caps.len() - 1..].to_vec(),
                    Vec::new(),
                )
            } else {
                (caps.to_vec(), rest.to_vec(), Vec::new())
            }
        }
        [von_last, first] => (first.clone(), von_last.clone(), Vec::new()),
        [von_last, junior, first, ..] => (first.clone(), von_last.clone(), junior.clone()),
    };
    let lowercase = von_last
        .iter()
        .take_while(|word| !is_capitalized(word))
        .count();
    let (von, last) = if lowercase > 0 && lowercase == von_last.len() {
        (
            von_last[..lowercase - 1].to_vec(),
            von_last[lowercase - 1..].to_vec(),
        )
    } else {
        (
            von_last[..lowercase].to_vec(),
            von_last[lowercase..].to_vec(),
        )
    };
    let join = |words: &[Vec<Inline>]| {
        let text = words
            .iter()
            .map(|word| stringify(word))
            .collect::<Vec<_>>()
            .join(" ");
        (!text.is_empty()).then_some(text)
    };
    let particle = join(&von);
    Name {
        family: join(&last),
        given: join(&first),
        dropping_particle: particle.clone().filter(|_| !use_prefix),
        non_dropping_particle: particle.filter(|_| use_prefix),
        suffix: join(&junior),
        literal: None,
        comma_suffix: option_set("juniorcomma"),
    }
    .into_meta()
}

/// BibLaTeX's `given=…, family=…, prefix=…, useprefix=true, suffix=…`.
fn extended_name(inlines: Vec<Inline>) -> Name {
    let pieces = split_str_when(inlines, |c| c == ',' || c == '=' || c == NBSP);
    let mut name = Name::default();
    for part in split_when(pieces, |inline| *inline == Inline::Str(",".into())) {
        let mut part = part.as_slice();
        while let [Inline::Space, rest @ ..] = part {
            part = rest;
        }
        let [Inline::Str(key), Inline::Str(equals), value @ ..] = part else {
            continue;
        };
        if equals != "=" {
            continue;
        }
        let text = stringify(value);
        match key.as_str() {
            "given" => {
                name.given = Some(match name.given.take() {
                    None => text.trim_start_matches(' ').to_owned(),
                    Some(given) => format!("{given} {text}"),
                })
            }
            "family" => name.family = Some(text),
            "prefix" => name.dropping_particle = Some(text),
            "useprefix" if matches!(value.first(), Some(Inline::Str(flag)) if flag == "true") => {
                name.non_dropping_particle = name.dropping_particle.take();
            }
            "suffix" => name.suffix = Some(text),
            _ => {}
        }
    }
    name
}

/// Spread run-together initials: `J.R.R.` becomes `J. R. R.`.
fn split_initials(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut output = Vec::new();
    for inline in inlines {
        let Inline::Str(text) = inline else {
            output.push(inline);
            continue;
        };
        let mut rest = text.as_str();
        loop {
            let chars: Vec<char> = rest.chars().take(4).collect();
            let splits = matches!(
                chars.as_slice(),
                [first, '.', second, ..] if first.is_uppercase() && second.is_uppercase()
                    && chars.get(3).is_none_or(|&c| c == '.')
            );
            if !splits {
                break;
            }
            let initial_length = chars[0].len_utf8() + 1;
            output.push(Inline::Str(rest[..initial_length].to_owned()));
            output.push(Inline::Space);
            rest = &rest[initial_length..];
        }
        output.push(Inline::Str(rest.to_owned()));
    }
    output
}

/// Split every string so that characters matching `split` stand alone.
pub(super) fn split_str_when(inlines: Vec<Inline>, split: impl Fn(char) -> bool) -> Vec<Inline> {
    let mut output = Vec::new();
    for inline in inlines {
        let Inline::Str(text) = inline else {
            output.push(inline);
            continue;
        };
        let mut current = String::new();
        for c in text.chars() {
            if split(c) {
                if !current.is_empty() {
                    output.push(Inline::Str(std::mem::take(&mut current)));
                }
                output.push(Inline::Str(c.to_string()));
            } else {
                current.push(c);
            }
        }
        if !current.is_empty() {
            output.push(Inline::Str(current));
        }
    }
    output
}

fn split_when(inlines: Vec<Inline>, separator: impl Fn(&Inline) -> bool) -> Vec<Vec<Inline>> {
    let mut parts = vec![Vec::new()];
    for inline in inlines {
        if separator(&inline) {
            parts.push(Vec::new());
        } else {
            parts
                .last_mut()
                .expect("parts start non-empty")
                .push(inline);
        }
    }
    parts
}

/// Words separated by spaces or no-break spaces; empty words are dropped.
fn words(inlines: Vec<Inline>) -> Vec<Vec<Inline>> {
    split_when(inlines, |inline| {
        *inline == Inline::Space || *inline == Inline::Str(NBSP.to_string())
    })
    .into_iter()
    .filter(|word| !word.is_empty())
    .collect()
}

/// Whether the first letter of a word's strings is uppercase; leading
/// digits and non-string inlines are skipped.
fn is_capitalized(word: &[Inline]) -> bool {
    for inline in word {
        let Inline::Str(text) = inline else {
            continue;
        };
        for c in text.chars() {
            if c.is_uppercase() {
                return true;
            }
            if !c.is_ascii_digit() {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words_of(text: &str) -> Vec<Inline> {
        let mut inlines = Vec::new();
        for (index, word) in text.split(' ').enumerate() {
            if index > 0 {
                inlines.push(Inline::Space);
            }
            inlines.push(Inline::Str(word.into()));
        }
        inlines
    }

    fn parts(text: &str) -> BTreeMap<String, String> {
        let MetaValue::Map(map) = name(words_of(text), &[]) else {
            unreachable!()
        };
        map.into_iter()
            .map(|(key, value)| match value {
                MetaValue::String(value) => (key, value),
                other => (key, format!("{other:?}")),
            })
            .collect()
    }

    #[test]
    fn particles_suffixes_and_initials_are_separated() {
        assert_eq!(
            parts("Charles de la Vallée Poussin")["dropping-particle"],
            "de la"
        );
        let smith = parts("Smith, Jr., John");
        assert_eq!(
            (smith["family"].as_str(), smith["suffix"].as_str()),
            ("Smith", "Jr.")
        );
        assert_eq!(parts("J.R.R. Tolkien")["given"], "J. R. R.");
        assert_eq!(parts("J.R.R.Tolkien")["family"], "R.Tolkien");
        assert_eq!(parts("van")["family"], "van");
    }
}
