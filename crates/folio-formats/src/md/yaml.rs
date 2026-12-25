//! YAML metadata shared by the Markdown and CommonMark readers.
use folio_core::model::{Block, Inline};
use std::collections::BTreeMap;

/// A YAML node reduced to what document metadata distinguishes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Text(String),
    Sequence(Vec<Value>),
    Mapping(BTreeMap<String, Value>),
}

/// Split a leading metadata block: the YAML text and the block's length.
pub(crate) fn metadata_block(source: &str) -> Option<(&str, usize)> {
    let first_end = source.find('\n')?;
    if source[..first_end].trim_end() != "---" {
        return None;
    }
    let start = first_end + 1;
    if source[start..].split('\n').next()?.trim().is_empty() {
        return None;
    }
    let mut at = start;
    while at < source.len() {
        let end = source[at..]
            .find('\n')
            .map_or(source.len(), |length| at + length);
        let line = &source[at..end];
        if (line.starts_with("---") || line.starts_with("...")) && line[3..].trim().is_empty() {
            return Some((&source[start..at], (end + 1).min(source.len())));
        }
        at = end + 1;
    }
    None
}

/// Normalize plain, block-mapping decimal integers the same way Pandoc does.
fn normalize_plain_decimal_integers(source: &str) -> String {
    source
        .split_inclusive('\n')
        .map(|line| {
            let Some(colon) = line.find(':') else {
                return line.to_owned();
            };
            let tail = &line[colon + 1..];
            let whitespace = tail.len() - tail.trim_start().len();
            let value = &tail[whitespace..];
            let digits = value.bytes().take_while(u8::is_ascii_digit).count();
            if digits < 2 || !value.starts_with('0') {
                return line.to_owned();
            }
            let suffix = &value[digits..];
            if !suffix.is_empty()
                && !suffix.starts_with('#')
                && !suffix.starts_with([' ', '\t', '\r', '\n'])
            {
                return line.to_owned();
            }
            let significant = value[..digits].trim_start_matches('0');
            let normalized = if significant.is_empty() {
                "0"
            } else {
                significant
            };
            format!("{}{normalized}{suffix}", &line[..colon + 1 + whitespace])
        })
        .collect()
}

/// Parse a metadata mapping. `None` means valid YAML that is not a mapping.
pub(crate) fn mapping(source: &str) -> Result<Option<BTreeMap<String, Value>>, String> {
    let normalized = normalize_plain_decimal_integers(source);
    let source = normalized.as_str();
    // The parser limits how many nodes aliases repeat, not how much text. What
    // it cannot read here, it reports below.
    if source.contains('*')
        && let Ok(TextBytes(bytes)) = serde_yaml::from_str(source)
        && !crate::repetition::may_copy(bytes.saturating_sub(source.len()))
    {
        return Err("aliases repeat more text than the limit allows".to_owned());
    }
    let value: serde_yaml::Value =
        serde_yaml::from_str(source).map_err(|error| describe(&error.to_string()))?;
    match value {
        serde_yaml::Value::Null => Ok(Some(BTreeMap::new())),
        serde_yaml::Value::Mapping(entries) => convert_mapping(entries).map(Some),
        _ => Ok(None),
    }
}

/// The bytes of text in a YAML document with its aliases followed. Reading it
/// copies no text.
struct TextBytes(usize);

impl<'de> serde::Deserialize<'de> for TextBytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Count;

        impl<'de> serde::de::Visitor<'de> for Count {
            type Value = TextBytes;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a YAML value")
            }
            fn visit_unit<E>(self) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_bool<E>(self, _: bool) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_i64<E>(self, _: i64) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_u64<E>(self, _: u64) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_f64<E>(self, _: f64) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_str<E>(self, text: &str) -> Result<TextBytes, E> {
                Ok(TextBytes(text.len()))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut items: A,
            ) -> Result<TextBytes, A::Error> {
                let mut total = 0_usize;
                while let Some(TextBytes(bytes)) = items.next_element()? {
                    total = total.saturating_add(bytes);
                }
                Ok(TextBytes(total))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut entries: A,
            ) -> Result<TextBytes, A::Error> {
                let mut total = 0_usize;
                while let Some((TextBytes(key), TextBytes(value))) = entries.next_entry()? {
                    total = total.saturating_add(key).saturating_add(value);
                }
                Ok(TextBytes(total))
            }
            fn visit_enum<A: serde::de::EnumAccess<'de>>(
                self,
                tagged: A,
            ) -> Result<TextBytes, A::Error> {
                use serde::de::VariantAccess;
                let (TextBytes(_), value) = tagged.variant()?;
                value.newtype_variant()
            }
        }

        deserializer.deserialize_any(Count)
    }
}

/// Name the commonest mistake, an unclosed flow collection, as Pandoc does.
fn describe(message: &str) -> String {
    let problem = if message.contains("did not find expected ',' or ']'") {
        "unterminated flow sequence: "
    } else if message.contains("did not find expected ',' or '}'") {
        "unterminated flow mapping: "
    } else {
        ""
    };
    format!("{problem}{message}")
}

fn convert_mapping(entries: serde_yaml::Mapping) -> Result<BTreeMap<String, Value>, String> {
    entries
        .into_iter()
        // Pandoc leaves fields whose name ends in `_` to other programs.
        .filter(|(key, _)| !key.as_str().is_some_and(|key| key.ends_with('_')))
        .map(|(key, value)| {
            let key = match convert(key)? {
                Value::Text(text) => text,
                Value::Null => "null".to_owned(),
                Value::Bool(value) => value.to_string(),
                Value::Sequence(_) | Value::Mapping(_) => {
                    return Err("metadata keys must be scalars".to_owned());
                }
            };
            Ok((key, convert(value)?))
        })
        .collect()
}

fn convert(value: serde_yaml::Value) -> Result<Value, String> {
    Ok(match value {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(value) => Value::Bool(value),
        serde_yaml::Value::Number(number) => Value::Text(number_text(&number)),
        serde_yaml::Value::String(text) => Value::Text(text),
        serde_yaml::Value::Sequence(items) => {
            Value::Sequence(items.into_iter().map(convert).collect::<Result<_, _>>()?)
        }
        serde_yaml::Value::Mapping(entries) => Value::Mapping(convert_mapping(entries)?),
        serde_yaml::Value::Tagged(tagged) => convert(tagged.value)?,
    })
}

/// Whole numbers print without a fraction.
fn number_text(number: &serde_yaml::Number) -> String {
    if let Some(value) = number.as_i64() {
        return value.to_string();
    }
    if let Some(value) = number.as_u64() {
        return value.to_string();
    }
    match number.as_f64() {
        Some(value) if number.is_f64() && value.fract() == 0.0 && value.abs() < 1e15 => {
            format!("{value:.0}")
        }
        _ => number.to_string(),
    }
}

/// Collapse the blocks of a metadata string into inline content; consecutive
/// blocks are separated by a line break.
pub(crate) fn blocks_to_inlines(blocks: Vec<Block>) -> Vec<Inline> {
    let mut out = Vec::new();
    for block in blocks {
        let inlines = match block {
            Block::Plain(inlines) | Block::Para(inlines) | Block::Header(_, _, inlines) => inlines,
            Block::LineBlock(lines) => {
                let mut joined = Vec::new();
                for line in lines {
                    if !joined.is_empty() {
                        joined.push(Inline::LineBreak);
                    }
                    joined.extend(line);
                }
                joined
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                blocks_to_inlines(items.into_iter().flatten().collect())
            }
            Block::DefinitionList(items) => {
                let mut joined = Vec::new();
                for (term, definitions) in items {
                    joined.extend(term);
                    joined.push(Inline::Str(":".into()));
                    joined.push(Inline::Space);
                    joined.extend(blocks_to_inlines(
                        definitions.into_iter().flatten().collect(),
                    ));
                }
                joined
            }
            Block::BlockQuote(inner) | Block::Div(_, inner) => blocks_to_inlines(inner),
            Block::CodeBlock(attr, text) => vec![Inline::Code(attr, text)],
            Block::RawBlock(format, text) => vec![Inline::RawInline(format, text)],
            Block::Figure(_, _, content) => blocks_to_inlines(content),
            Block::HorizontalRule | Block::Table(_) => Vec::new(),
        };
        if inlines.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(Inline::LineBreak);
        }
        out.extend(inlines);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Value, mapping, normalize_plain_decimal_integers};
    use crate::repetition::CopyBudget;

    #[test]
    fn plain_decimal_metadata_numbers_drop_leading_zeroes_without_touching_quotes() {
        let source = "plain: 0999\nquoted: \"0999\"\nzero: 000\n";
        assert_eq!(
            normalize_plain_decimal_integers(source),
            "plain: 999\nquoted: \"0999\"\nzero: 0\n"
        );
        let mapped = mapping(source).unwrap().unwrap();
        assert_eq!(mapped["plain"], Value::Text("999".into()));
        assert_eq!(mapped["quoted"], Value::Text("0999".into()));
    }

    #[test]
    fn text_that_aliases_repeat_is_charged_before_it_is_copied() {
        let source = "tide: &tide \"west quay\"\nlist: [*tide, *tide, !note *tide]\n";
        // An alias cannot carry a tag; the parser reports that itself.
        assert!(mapping(source).is_err());
        let source = format!(
            "tide: &tide \"{}\"\nlist: [*tide, *tide]\n",
            "x".repeat(100)
        );
        let read = |bytes| {
            let budget = CopyBudget::new(bytes);
            budget.within(|| mapping(&source))
        };
        assert!(read(300).is_ok());
        assert!(read(20).unwrap_err().contains("aliases"));
        let tagged = "tide: !note &tide [a, {b: 1.5, c: true, d: ~}]\nagain: *tide\n";
        assert!(mapping(tagged).unwrap().is_some());
    }

    #[test]
    fn flow_sibling_aliases_and_literal_alias_like_text_are_accepted() {
        let source = "ports: [&port quay, *port, *port]\nlabel: '*port &port' # *port &other\n";
        let budget = CopyBudget::new(0);
        let mapped = budget.clone().within(|| mapping(source)).unwrap().unwrap();
        assert!(!budget.is_exceeded());
        assert_eq!(
            mapped["ports"],
            Value::Sequence(vec![Value::Text("quay".into()); 3])
        );
        assert_eq!(mapped["label"], Value::Text("*port &port".into()));
    }
}
