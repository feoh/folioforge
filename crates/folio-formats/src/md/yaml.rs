//! YAML metadata shared by the Markdown and CommonMark readers.
use folio_core::model::{Block, Inline};
use std::collections::BTreeMap;

/// A YAML node reduced to what document metadata distinguishes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(String),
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

/// Parse a metadata mapping. `None` means valid YAML that is not a mapping.
pub(crate) fn mapping(source: &str) -> Result<Option<BTreeMap<String, Value>>, String> {
    let normalized = normalize_plain_decimal_integers(source);
    // The parser limits how many nodes aliases repeat, not how much text. What
    // it cannot read here, it reports below.
    if source.contains('*')
        && let Ok(TextBytes(bytes)) = serde_yaml::from_str(&normalized)
        && !crate::repetition::may_copy(bytes.saturating_sub(source.len()))
    {
        return Err("aliases repeat more text than the limit allows".to_owned());
    }
    let value: serde_yaml::Value =
        serde_yaml::from_str(&normalized).map_err(|error| describe(&error.to_string()))?;
    match value {
        serde_yaml::Value::Null => Ok(Some(BTreeMap::new())),
        serde_yaml::Value::Mapping(entries) => convert_mapping(entries).map(Some),
        _ => Ok(None),
    }
}

/// YAML 1.1 reads an unquoted leading-zero decimal as a number. Tag it before
/// parsing so the YAML 1.2 parser keeps its numeric type without changing text.
fn normalize_plain_decimal_integers(source: &str) -> String {
    source
        .split_inclusive('\n')
        .map(|line| {
            let (body, ending) = line
                .strip_suffix('\n')
                .map_or((line, ""), |body| (body, "\n"));
            let Some(colon) = mapping_colon(body) else {
                return line.to_owned();
            };
            let value = &body[colon + 1..];
            let whitespace = value.len() - value.trim_start().len();
            let scalar = &value[whitespace..];
            let end = scalar.find([' ', '\t', '\r', '#']).unwrap_or(scalar.len());
            let digits = &scalar[..end];
            if digits.len() < 2
                || !digits.starts_with('0')
                || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return line.to_owned();
            }
            let normalized = digits.trim_start_matches('0');
            let normalized = if normalized.is_empty() {
                "0"
            } else {
                normalized
            };
            format!(
                "{}{}{}{}{}{}",
                &body[..colon + 1],
                &value[..whitespace],
                "!folioforge-number ",
                normalized,
                &scalar[end..],
                ending
            )
        })
        .collect()
}

fn mapping_colon(line: &str) -> Option<usize> {
    let mut quote = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if let Some(delimiter) = quote {
            if delimiter == '"' && character == '\\' && !escaped {
                escaped = true;
                continue;
            }
            if character == delimiter && !escaped {
                if delimiter == '\'' && line[index + 1..].starts_with('\'') {
                    escaped = true;
                    continue;
                }
                quote = None;
            }
            escaped = false;
        } else if character == '#' {
            return None;
        } else if character == '\'' || character == '"' {
            quote = Some(character);
        } else if character == ':' {
            return Some(index);
        }
    }
    None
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
                Value::Number(number) => number,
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
        serde_yaml::Value::Tagged(tagged) => {
            let custom_number = tagged.tag.to_string() == "!folioforge-number";
            let value = convert(tagged.value)?;
            if custom_number {
                match value {
                    Value::Text(number) | Value::Number(number) => Value::Number(number),
                    _ => return Err("a normalized YAML number must be numeric".to_owned()),
                }
            } else {
                value
            }
        }
    })
}

/// Whole numbers print without a fraction.
fn number_text(number: &serde_yaml::Number) -> String {
    match number.as_f64() {
        Some(value) if number.is_f64() && value.fract() == 0.0 && value.abs() < 1e15 => {
            format!("{value:.0}")
        }
        _ => number.to_string(),
    }
}

pub(crate) fn is_date_variable(key: &str) -> bool {
    matches!(
        key,
        "accessed" | "available-date" | "event-date" | "issued" | "original-date" | "submitted"
    )
}

pub(crate) fn numeric_date(number: &str) -> Value {
    let parts = match number
        .parse::<i64>()
        .ok()
        .filter(|year| (1000..=9999).contains(year))
    {
        Some(year) => Value::Sequence(vec![Value::Sequence(vec![Value::Text(year.to_string())])]),
        None => Value::Sequence(Vec::new()),
    };
    Value::Mapping(BTreeMap::from([("date-parts".to_owned(), parts)]))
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
    use super::{Value, mapping, numeric_date};
    use crate::repetition::CopyBudget;
    use std::collections::BTreeMap;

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
    fn plain_numeric_dates_keep_their_type_and_year_range() {
        let mapped = mapping("plain: 0999\nquoted: '0999'\nvalid: 2001\n")
            .unwrap()
            .unwrap();
        assert_eq!(mapped["plain"], Value::Number("999".into()));
        assert_eq!(mapped["quoted"], Value::Text("0999".into()));
        assert_eq!(
            numeric_date("999"),
            Value::Mapping(BTreeMap::from([(
                "date-parts".into(),
                Value::Sequence(Vec::new()),
            )]))
        );
        assert_eq!(
            numeric_date("2001"),
            Value::Mapping(BTreeMap::from([(
                "date-parts".into(),
                Value::Sequence(vec![Value::Sequence(vec![Value::Text("2001".into())])]),
            )]))
        );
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
