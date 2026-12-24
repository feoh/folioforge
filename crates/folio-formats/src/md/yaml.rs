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

/// Parse a metadata mapping. `None` means valid YAML that is not a mapping.
pub(crate) fn mapping(source: &str) -> Result<Option<BTreeMap<String, Value>>, String> {
    let value: serde_yaml::Value =
        serde_yaml::from_str(source).map_err(|error| describe(&error.to_string()))?;
    match value {
        serde_yaml::Value::Null => Ok(Some(BTreeMap::new())),
        serde_yaml::Value::Mapping(entries) => convert_mapping(entries).map(Some),
        _ => Ok(None),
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
    use super::{Value, mapping};
    use crate::repetition::CopyBudget;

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
