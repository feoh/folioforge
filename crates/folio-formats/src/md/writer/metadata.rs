//! The metadata that precedes a complete document.
use crate::layout::{Doc, Node, cat, cr, hang, nest, space, text, vcat};
use crate::template::{TemplateContext, TemplateValue};
use std::collections::BTreeMap;

pub(super) fn yaml_block(metadata: &TemplateContext) -> Doc {
    if metadata.is_empty() {
        return Doc::default();
    }
    vcat(["---".into(), yaml_fields(metadata.fields()), "---".into()])
}

fn yaml_fields(fields: &BTreeMap<String, TemplateValue>) -> Doc {
    vcat(sorted(fields).into_iter().filter_map(|(name, value)| {
        let marker = format!("{}:", yaml_key_scalar(text(name)).render(None));
        Some(match value {
            TemplateValue::Null => return None,
            TemplateValue::List(values) if values.is_empty() => return None,
            TemplateValue::List(_) => cat![marker, cr(), yaml_value(value)],
            TemplateValue::Map(fields) if !fields.is_empty() => {
                cat![marker, cr(), nest(2, yaml_value(value))]
            }
            TemplateValue::Text(doc) if doc.is_empty() => return None,
            _ => hang(2, cat![marker, " "], yaml_value(value)),
        })
    }))
}

/// The fields in the order of their names, whatever their case.
fn sorted(fields: &BTreeMap<String, TemplateValue>) -> Vec<(&String, &TemplateValue)> {
    let mut fields = Vec::from_iter(fields);
    fields.sort_by_cached_key(|(name, _)| name.to_lowercase());
    fields
}

fn yaml_value(value: &TemplateValue) -> Doc {
    match value {
        TemplateValue::Null => Doc::default(),
        TemplateValue::Bool(value) => value.to_string().into(),
        TemplateValue::Text(doc) => yaml_scalar(doc.clone()),
        TemplateValue::List(values) => vcat(values.iter().map(|value| {
            let contents = match value {
                TemplateValue::Map(fields) if fields.is_empty() => Doc::default(),
                _ => yaml_value(value),
            };
            hang(2, "- ", contents)
        })),
        TemplateValue::Map(fields) if fields.is_empty() => "{}".into(),
        TemplateValue::Map(fields) => yaml_fields(fields),
    }
}

fn yaml_scalar(doc: Doc) -> Doc {
    let mut source = doc.render(None);
    // Rendering drops boundary spaces; they still affect Pandoc's quote choice.
    if matches!(doc.nodes().first(), Some(Node::Space)) {
        source.insert(0, ' ');
    }
    if matches!(doc.nodes().last(), Some(Node::Space)) {
        source.push(' ');
    }
    if doc.nodes().iter().any(is_break) {
        return cat!["|", cr(), doc];
    }
    if !needs_quotes(&source) {
        return doc;
    }
    quoted_scalar(doc)
}

fn yaml_key_scalar(doc: Doc) -> Doc {
    let source = doc.render(None);
    if !needs_key_quotes(&source) {
        return doc;
    }
    quoted_scalar(doc)
}

fn quoted_scalar(mut doc: Doc) -> Doc {
    doc.replace_in_text("\\", "\\\\");
    doc.replace_in_text("\"", "\\\"");
    cat!["\"", doc, "\""]
}

fn is_break(node: &Node) -> bool {
    match node {
        Node::Cr | Node::NewLine | Node::Blank(_) => true,
        Node::Lines(text) => text.contains('\n'),
        Node::Prefixed(_, inner) | Node::Flush(inner) => inner.nodes().iter().any(is_break),
        _ => false,
    }
}

/// Whether a YAML mapping key would terminate or change the mapping.
fn needs_key_quotes(source: &str) -> bool {
    source.trim() != source
        || source.contains(['\n', '\r'])
        || source.starts_with([
            '{', '}', '[', ']', ',', '&', '*', '!', '%', '@', '`', '|', '>', '?', '"', '\'', '-',
            '#',
        ])
        || source.ends_with(':')
        || source.contains(": ")
        || source.contains(" #")
}

/// Whether a YAML value's plain text would resolve to something else.
fn needs_quotes(source: &str) -> bool {
    const WORDS: [&str; 26] = [
        "true", "True", "TRUE", "false", "False", "FALSE", "yes", "Yes", "YES", "no", "No", "NO",
        "on", "On", "ON", "off", "Off", "OFF", "y", "Y", "n", "N", "null", "Null", "NULL", "~",
    ];
    source.contains([':', '#'])
        || source.starts_with([
            '{', '}', '[', ']', ',', '&', '*', '!', '%', '@', '`', '|', '>', '?', '"', '\'', '-',
        ])
        || WORDS.contains(&source)
        || is_number_with_leading_zero(source)
        || is_number_with_final_zero(source)
}

/// A decimal fraction whose last digit, perhaps one of the exponent, is a zero.
fn is_number_with_final_zero(source: &str) -> bool {
    let digits = |digits: &str| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    let (mantissa, exponent) = match source.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (source, None),
    };
    source.ends_with('0')
        && mantissa
            .split_once('.')
            .is_some_and(|(whole, fraction)| digits(whole) && digits(fraction))
        && exponent.is_none_or(|exponent| {
            digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent))
        })
}

fn is_number_with_leading_zero(source: &str) -> bool {
    let Some(rest) = source.strip_prefix('0') else {
        return false;
    };
    let all = |digits: &str, radix: u32| {
        !digits.is_empty() && digits.chars().all(|digit| digit.is_digit(radix))
    };
    if let Some(digits) = rest.strip_prefix(['x', 'X']) {
        return all(digits, 16);
    }
    if let Some(digits) = rest.strip_prefix(['o', 'O']) {
        return all(digits, 8);
    }
    let (mantissa, exponent) = match rest.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (rest, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    (whole.is_empty() || all(whole, 10))
        && fraction.is_none_or(|digits| all(digits, 10))
        && exponent.is_none_or(|digits| all(digits.trim_start_matches(['+', '-']), 10))
}

/// Pandoc's title block: percent signs before the title, authors and date.
pub(super) fn percent_block(metadata: &TemplateContext) -> Doc {
    if metadata.is_empty() {
        return Doc::default();
    }
    vcat([
        hang(2, "% ", metadata.text("title").unwrap_or_default()),
        hang(2, "% ", vcat(metadata.texts("author"))),
        hang(2, "% ", metadata.text("date").unwrap_or_default()),
    ])
}

/// The key-value pairs of MultiMarkdown, where a dot stands for a blank line.
pub(super) fn multimarkdown_block(metadata: &TemplateContext) -> Doc {
    vcat(
        sorted(metadata.fields())
            .into_iter()
            .filter_map(|(name, value)| {
                match value {
                    TemplateValue::Text(doc) if !doc.is_empty() => {
                        let marker = cat![format!("{name}:"), space()];
                        Some(hang(2, marker, with_dotted_blank_lines(doc.clone())))
                    }
                    TemplateValue::List(values) if !values.is_empty() => {
                        let mut line = cat![format!("{name}:"), space()];
                        let texts = values.iter().filter_map(|value| match value {
                            TemplateValue::Text(text) => Some(text),
                            _ => None,
                        });
                        for (index, text) in texts.enumerate() {
                            if index > 0 {
                                line.push("; ");
                            }
                            line.push(text.clone());
                        }
                        Some(line)
                    }
                    _ => None,
                }
            }),
    )
}

fn with_dotted_blank_lines(doc: Doc) -> Doc {
    let mut result = Doc::default();
    let doc = doc.chomp();
    // The marks of a quote also stand on the line that the name begins.
    let mut first = doc.nodes().first();
    while let Some(Node::Prefixed(mark, quoted)) = first {
        result.push(mark.as_str());
        first = quoted.nodes().first();
    }
    for node in doc.nodes() {
        match node {
            // More than one blank line comes from raw text, which stays.
            Node::Blank(1) => result.push(cat![cr(), ".", cr()]),
            node => result.push(node.clone()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{needs_quotes, yaml_fields};
    use crate::layout::{cat, space, text};
    use crate::template::TemplateValue;
    use std::collections::BTreeMap;

    #[test]
    fn yaml_fields_leave_boundary_spaces_unquoted() {
        let fields = BTreeMap::from([
            (
                "leading".to_owned(),
                TemplateValue::Text(cat![space(), text("y")]),
            ),
            (
                "trailing".to_owned(),
                TemplateValue::Text(cat![text("y"), space()]),
            ),
        ]);
        assert!(!needs_quotes(" y"));
        assert!(!needs_quotes("y "));
        assert_eq!(
            yaml_fields(&fields).render(None),
            "leading:  y\ntrailing: y"
        );
    }
}
