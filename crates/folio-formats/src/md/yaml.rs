//! YAML metadata shared by the Markdown and CommonMark readers.
use crate::repetition::may_copy;
use folio_core::model::{Block, Inline};
use std::collections::{BTreeMap, HashMap};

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
    if !may_copy(alias_bytes(source)) {
        return Err("aliases take more memory than the limit allows".to_owned());
    }
    let value: serde_yaml::Value =
        serde_yaml::from_str(source).map_err(|error| describe(&error.to_string()))?;
    match value {
        serde_yaml::Value::Null => Ok(Some(BTreeMap::new())),
        serde_yaml::Value::Mapping(entries) => convert_mapping(entries).map(Some),
        _ => Ok(None),
    }
}

/// About how many bytes the aliases of a YAML text repeat. An anchor's node is
/// taken to reach up to the next line that is not indented more than its own,
/// or to where the brackets after it close.
fn alias_bytes(source: &str) -> usize {
    struct Open<'a> {
        name: &'a str,
        indent: usize,
        start: usize,
        brackets: i32,
        /// The quotation mark around its value, until the value ends, and
        /// whether it has begun.
        quote: Option<(char, bool)>,
    }
    if !source.contains('&') || !source.contains('*') {
        return 0;
    }
    let is_end = |ch: char| ch.is_whitespace() || matches!(ch, ',' | '[' | ']' | '{' | '}');
    let mut total = 0_usize;
    let mut aliases = 0_usize;
    let mut open: Vec<Open> = Vec::new();
    // The size of a finished node, or where one that is still open starts.
    let mut sizes: HashMap<&str, Result<usize, usize>> = HashMap::new();
    let mut brackets = 0;
    for line in source.split_inclusive('\n') {
        let content = line.trim_start_matches(' ');
        let first = line.len() - content.len();
        // What follows `- ` belongs to the item, which is indented as well.
        let indent = line.len() - line.trim_start_matches([' ', '-']).len();
        let is_item = content.starts_with("- ");
        while let Some(last) = open.last().filter(|last| {
            !content.trim_end().is_empty()
                && brackets <= last.brackets
                && last.quote.is_none()
                && (first < last.indent || first == last.indent && !is_item)
        }) {
            sizes.insert(last.name, Ok(total.saturating_sub(last.start)));
            open.pop();
        }
        let mut previous = ' ';
        for (at, ch) in line.char_indices() {
            match ch {
                '[' | '{' => brackets += 1,
                ']' | '}' => brackets -= 1,
                '&' | '*' if is_end(previous) => {
                    let rest = &line[at + 1..];
                    let name = &rest[..rest.find(is_end).unwrap_or(rest.len())];
                    let value = rest[name.len()..].trim_start().chars().next();
                    if ch == '&' {
                        sizes.insert(name, Err(total));
                        open.push(Open {
                            name,
                            indent,
                            start: total,
                            brackets,
                            quote: value
                                .filter(|ch| matches!(ch, '"' | '\''))
                                .map(|ch| (ch, false)),
                        });
                    } else {
                        // An alias can stand on the line of its anchor.
                        let size = match sizes.get(name) {
                            Some(Err(start)) => total.saturating_sub(*start),
                            Some(Ok(size)) => *size,
                            None => 0,
                        };
                        total = total.saturating_add(size);
                        aliases = aliases.saturating_add(size);
                    }
                }
                '"' | '\'' if previous != '\\' => {
                    if let Some(last) = open.last_mut() {
                        // The first mark opens the value, the next one closes it.
                        match last.quote {
                            Some((mark, true)) if mark == ch => last.quote = None,
                            Some((mark, false)) if mark == ch => last.quote = Some((mark, true)),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            previous = ch;
            total = total.saturating_add(ch.len_utf8());
        }
    }
    aliases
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
    use super::*;

    #[test]
    fn aliases_count_as_what_they_repeat() {
        assert_eq!(alias_bytes("a: &a xx\nb: yy\n"), 0);
        assert_eq!(alias_bytes("a: R&D\nb: '*x*'\n"), 0);
        let one = alias_bytes("a: &a xxxxxxxxxx\nb: *a\n");
        assert!((10..20).contains(&one), "{one}");
        let list = "a: &a\n- xxxxxxxxxx\n- xxxxxxxxxx\nb: *a\n";
        assert!((20..40).contains(&alias_bytes(list)));
        let siblings = format!("- &a xxxxxxxxxx\n{}", "- *a\n".repeat(50));
        assert!(alias_bytes(&siblings) < 50 * 20);
        let quoted = format!("a: &a \"x\n{}\"\nb: *a\n", "y ".repeat(50));
        assert!(alias_bytes(&quoted) > 100);
        let nested = "a: &a [x, x]\nb: &b [*a, *a]\nc: &c [*b, *b]\nd: [*c, *c]\n";
        assert!(alias_bytes(nested) > 14 * 6);
    }
}
