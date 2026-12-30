//! Attribute syntax: `{#id .class key=value}`, `{=format}` and bare
//! MultiMarkdown `key=value` pairs.
use super::scan::character_reference;
use folio_core::model::Attr;

enum Item {
    Identifier(String),
    Class(String),
    KeyValue(String, String),
}

fn skip_blank(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut newlines = 0;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b' ' | b'\t' => {}
            b'\n' if newlines == 0 => newlines += 1,
            _ => break,
        }
        at += 1;
    }
    at
}

fn name_length(text: &str) -> usize {
    text.char_indices()
        .find(|(index, ch)| {
            if *index == 0 {
                !(ch.is_alphanumeric() || *ch == '_')
            } else {
                !(ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'))
            }
        })
        .map_or(text.len(), |(index, _)| index)
}

/// The characters that a backslash escapes without `all_symbols_escapable`.
pub(super) const BASIC_ESCAPABLE: &str = "\\`*_{}[]()>#+-.!";

/// A `key=value` pair; returns the bytes consumed.
pub(super) fn key_value(text: &str, all_escapable: bool) -> Option<(String, String, usize)> {
    let key = name_length(text);
    if key == 0 || !text[key..].starts_with('=') {
        return None;
    }
    let start = key + 1;
    // A quotation mark before a space opens nothing and belongs to the value.
    let quote = text[start..]
        .chars()
        .next()
        .filter(|ch| matches!(ch, '"' | '\''))
        .filter(|_| !text[start + 1..].starts_with(char::is_whitespace));
    let (value, end) = quote
        .and_then(|quote| value(text, start + 1, Some(quote), all_escapable))
        .or_else(|| value(text, start, None, all_escapable))?;
    Some((text[..key].to_owned(), value, end))
}

/// The value from `at` to the closing quotation mark, or to the next space
/// without one, and where it ends.
fn value(
    text: &str,
    mut at: usize,
    quote: Option<char>,
    all_escapable: bool,
) -> Option<(String, usize)> {
    let mut value = String::new();
    loop {
        let Some(ch) = text[at..].chars().next() else {
            if quote.is_some() {
                return None;
            }
            break;
        };
        match quote {
            Some(quote) if ch == quote => {
                at += 1;
                break;
            }
            None if matches!(ch, ' ' | '\t' | '\n' | '\r' | '}') => break,
            _ => {}
        }
        if ch == '\\'
            && let Some(next) = text[at + 1..].chars().next()
            && if all_escapable {
                !next.is_alphanumeric() && next != '\n'
            } else {
                BASIC_ESCAPABLE.contains(next)
            }
        {
            value.push(next);
            at += 1 + next.len_utf8();
        } else if ch == '&'
            && quote.is_some()
            && let Some((decoded, length)) = character_reference(&text[at..])
        {
            value.push_str(&decoded);
            at += length;
        } else if ch == '\n' {
            // No value goes on after an empty line.
            if text[at + 1..]
                .trim_start_matches([' ', '\t'])
                .starts_with('\n')
            {
                return None;
            }
            value.push(' ');
            at += 1;
        } else {
            value.push(ch);
            at += ch.len_utf8();
        }
    }
    Some((value, at))
}

fn item(text: &str, all_escapable: bool) -> Option<(Item, usize)> {
    match text.chars().next()? {
        '#' => {
            let length = text[1..]
                .char_indices()
                .find(|(_, ch)| {
                    super::scan::is_space(*ch) || matches!(ch, '}' | '{' | '"' | '\'' | '#' | '=')
                })
                .map_or(text.len() - 1, |(index, _)| index);
            (length > 0).then(|| (Item::Identifier(text[1..=length].to_owned()), 1 + length))
        }
        '.' => {
            let length = name_length(&text[1..]);
            (length > 0).then(|| (Item::Class(text[1..=length].to_owned()), 1 + length))
        }
        '-' => Some((Item::Class("unnumbered".to_owned()), 1)),
        _ => {
            let (key, value, length) = key_value(text, all_escapable)?;
            Some((Item::KeyValue(key, value), length))
        }
    }
}

/// Fold one `key=value` pair into attributes; `id` and `class` are special.
pub(super) fn add_key_value(attr: &mut Attr, key: String, value: String) {
    match key.as_str() {
        "id" => attr.identifier = value,
        "class" => attr
            .classes
            .extend(value.split_whitespace().map(str::to_owned)),
        _ => attr.key_values.push((key, value)),
    }
}

/// Parse a brace-delimited attribute group; returns the bytes consumed.
pub(super) fn attributes(text: &str, all_escapable: bool) -> Option<(Attr, usize)> {
    if !text.starts_with('{') {
        return None;
    }
    let mut at = skip_blank(text, 1);
    let mut attr = Attr::empty();
    while !text[at..].starts_with('}') {
        let (item, length) = item(&text[at..], all_escapable)?;
        match item {
            Item::Identifier(identifier) => attr.identifier = identifier,
            Item::Class(class) => attr.classes.push(class),
            Item::KeyValue(key, value) => add_key_value(&mut attr, key, value),
        }
        at = skip_blank(text, at + length);
    }
    Some((attr, at + 1))
}

/// Parse `{=format}`, which stays in its line; returns the bytes consumed.
pub(super) fn raw_attribute(text: &str) -> Option<(String, usize)> {
    let skip_blank = |text: &str, at: usize| at + super::scan::spaces(&text[at..]);
    let mut at = skip_blank(text, usize::from(text.starts_with('{')));
    if !text.starts_with('{') || !text[at..].starts_with('=') {
        return None;
    }
    at += 1;
    let length = text[at..]
        .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | '_')))
        .unwrap_or(text.len() - at);
    if length == 0 {
        return None;
    }
    let format = text[at..at + length].to_owned();
    at = skip_blank(text, at + length);
    text[at..].starts_with('}').then_some((format, at + 1))
}
