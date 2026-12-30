//! `{#id .class key=value}` attribute syntax used by the `attributes`,
//! `fenced_divs`, `bracketed_spans` and `raw_attribute` extensions.
use super::scan::decode_entity;
use folio_core::model::Attr;

/// Parse one or more adjacent attribute groups; returns the merged attributes and bytes consumed.
pub(super) fn parse_attributes(text: &str) -> Option<(Attr, usize)> {
    let mut attr = Attr::empty();
    let mut consumed = 0;
    while let Some(length) = parse_group(&text[consumed..], &mut attr) {
        consumed += length;
    }
    drop_repeated_classes(&mut attr);
    (consumed > 0).then_some((attr, consumed))
}

/// Attributes that stand together name a class once, where it comes last.
pub(super) fn drop_repeated_classes(attr: &mut Attr) {
    let mut index = 0;
    while index < attr.classes.len() {
        if attr.classes[index + 1..].contains(&attr.classes[index]) {
            attr.classes.remove(index);
        } else {
            index += 1;
        }
    }
}

/// Merge parsed attributes in front of existing ones, whose identifier and
/// keys win, as Pandoc does for spans.
pub(super) fn prepend_attributes(existing: &mut Attr, added: Attr) {
    if existing.identifier.is_empty() {
        existing.identifier = added.identifier;
    }
    let mut classes = added.classes;
    classes.append(&mut existing.classes);
    existing.classes = classes;
    let mut key_values = added.key_values;
    key_values.retain(|(key, _)| existing.key_values.iter().all(|(known, _)| known != key));
    key_values.append(&mut existing.key_values);
    existing.key_values = key_values;
}

/// Merge later attributes after earlier ones: the first identifier wins, classes
/// accumulate in order and a repeated key takes the later value.
pub(super) fn append_attributes(base: &mut Attr, added: Attr) {
    if base.identifier.is_empty() {
        base.identifier = added.identifier;
    }
    base.classes.extend(added.classes);
    for (key, value) in added.key_values {
        base.key_values.retain(|(existing, _)| *existing != key);
        base.key_values.push((key, value));
    }
}

/// Parse `{=format}`, which can have spaces and line ends before the equals
/// sign and after the name; returns the format name and bytes consumed.
pub(super) fn parse_raw_attribute(text: &str) -> Option<(String, usize)> {
    let mut index = 1 + whitespace_len(text.strip_prefix('{')?);
    let name = text[index..].strip_prefix('=')?;
    let length = run_len(name, char::is_alphanumeric);
    if length == 0 {
        return None;
    }
    index += 1 + length;
    index += whitespace_len(&text[index..]);
    text[index..]
        .starts_with('}')
        .then(|| (name[..length].to_owned(), index + 1))
}

fn whitespace_len(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t', '\n']).len()
}

fn run_len(text: &str, allowed: impl Fn(char) -> bool) -> usize {
    text.char_indices()
        .find(|(_, ch)| !allowed(*ch))
        .map_or(text.len(), |(index, _)| index)
}

fn parse_group(text: &str, attr: &mut Attr) -> Option<usize> {
    let mut index = 1 + whitespace_len(text.strip_prefix('{')?);
    let mut items = Vec::new();
    loop {
        let (item, length) = parse_item(&text[index..])?;
        items.push(item);
        index += length;
        let whitespace = whitespace_len(&text[index..]);
        index += whitespace;
        if text[index..].starts_with('}') {
            index += 1;
            break;
        }
        if whitespace == 0 {
            return None;
        }
    }
    for (key, value) in items {
        match key.as_str() {
            "id" => {
                if attr.identifier.is_empty() {
                    attr.identifier = value;
                }
            }
            "class" => attr
                .classes
                .extend(value.split_whitespace().map(str::to_owned)),
            _ => {
                attr.key_values.retain(|(existing, _)| *existing != key);
                attr.key_values.push((key, value));
            }
        }
    }
    Some(index)
}

/// One `#id`, `.class` or `key=value` item, normalized to a key/value pair.
fn parse_item(text: &str) -> Option<((String, String), usize)> {
    let name_char = |ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.');
    if let Some(rest) = text.strip_prefix('#') {
        let length = run_len(rest, name_char);
        return (length > 0).then(|| (("id".to_owned(), rest[..length].to_owned()), 1 + length));
    }
    if let Some(rest) = text.strip_prefix('.') {
        let length = run_len(rest, |ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'));
        return (length > 0).then(|| (("class".to_owned(), rest[..length].to_owned()), 1 + length));
    }
    if !text
        .chars()
        .next()
        .is_some_and(|ch| ch.is_alphabetic() || ch == '_')
    {
        return None;
    }
    let key_length = run_len(text, name_char);
    let rest = text[key_length..].strip_prefix('=')?;
    let (value, value_length) = if let Some(quoted) = rest.strip_prefix('"') {
        let close = quoted.find('"')?;
        (&quoted[..close], close + 2)
    } else {
        let length = run_len(rest, |ch| {
            !ch.is_whitespace() && !matches!(ch, '"' | '\'' | '=' | '<' | '>' | '`' | '}')
        });
        if length == 0 {
            return None;
        }
        (&rest[..length], length)
    };
    Some((
        (text[..key_length].to_owned(), decode_entities(value)),
        key_length + 1 + value_length,
    ))
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(ch) = text[index..].chars().next() {
        if ch == '&'
            && let Some((decoded, consumed)) = decode_entity(&text[index..])
        {
            out.push_str(&decoded);
            index += consumed;
            continue;
        }
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}
