//! Inline Haddock markup: haddock-library 1.11's `parseParagraph`.
//!
//! Each parser takes the whole character slice and a start position and
//! returns the parsed node with the position after it, or `None` without
//! consuming anything (Parsec `try` semantics).
use super::markup::{self, Doc, Identifier, Text};
use super::{is_alpha, is_alpha_num, is_horizontal_space, is_space, is_symbol, is_upper};
use crate::common::closing::MarkPlaces;
use std::ops::Deref;

/// Characters at which plain text stops so another inline parser can start.
const SPECIAL: &[char] = &['_', '/', '<', '@', '"', '&', '\'', '`', '#', '[', ' '];

type Parsed<T> = Option<(T, usize)>;

/// Text with the places of the marks that can close markup in it.
pub(super) struct Source<'a> {
    text: &'a [char],
    marks: MarkPlaces,
}

impl Deref for Source<'_> {
    type Target = [char];

    fn deref(&self) -> &[char] {
        self.text
    }
}

impl<'a> Source<'a> {
    pub(super) fn new(text: &'a [char]) -> Self {
        Self {
            text,
            marks: MarkPlaces::default(),
        }
    }

    /// Whether `mark` occurs from `pos` on, or in the rest of the line. The
    /// parsers below would take quadratic time to find out that it does not.
    fn closes(&self, pos: usize, mark: &'static str, single_line: bool) -> bool {
        let place = self.marks.next(self.text, mark, pos);
        place.is_some_and(|place| {
            !single_line
                || self
                    .marks
                    .next(self.text, "\n", pos)
                    .is_none_or(|line_end| place < line_end)
        })
    }
}

/// `parseText`: drop leading whitespace, then parse inline markup.
pub(super) fn parse_text(text: &[char]) -> Doc {
    let start = text.iter().take_while(|ch| is_space(**ch)).count();
    parse_paragraph(&text[start..])
}

/// `parseParagraph`: inline markup over the whole text.
pub(super) fn parse_paragraph(text: &[char]) -> Doc {
    let text = &Source::new(text);
    let mut atoms = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let Some((doc, next)) = inline(text, pos) else {
            break;
        };
        atoms.push(doc);
        pos = next;
    }
    markup::concat(atoms)
}

fn inline(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    monospace(s, pos)
        .or_else(|| anchor(s, pos))
        .or_else(|| identifier(s, pos))
        .or_else(|| module_name(s, pos))
        .or_else(|| picture(s, pos))
        .or_else(|| math_display(s, pos))
        .or_else(|| math_inline(s, pos))
        .or_else(|| markdown_image(s, pos))
        .or_else(|| markdown_link(s, pos))
        .or_else(|| angle_bracket_link(s, pos))
        .or_else(|| auto_url(s, pos))
        .or_else(|| bold(s, pos))
        .or_else(|| emphasis(s, pos))
        .or_else(|| encoded_char(s, pos))
        .or_else(|| plain_string(s, pos))
        .or_else(|| special_char(s, pos))
}

pub(super) fn literal(s: &[char], pos: usize, lit: &str) -> Option<usize> {
    let mut at = pos;
    for expected in lit.chars() {
        if s.get(at) != Some(&expected) {
            return None;
        }
        at += 1;
    }
    Some(at)
}

/// `takeWhile_`: like `takeWhile`, but a backslash also accepts the next
/// character unconditionally.
pub(super) fn take_while_escaped(s: &[char], pos: usize, keep: impl Fn(char) -> bool) -> usize {
    let mut at = pos;
    let mut escaped = false;
    while let Some(&ch) = s.get(at) {
        if escaped {
            escaped = false;
        } else if !keep(ch) {
            break;
        } else {
            escaped = ch == '\\';
        }
        at += 1;
    }
    at
}

/// `takeUntil`: scan to the end marker (honouring backslash escapes), require
/// that the consumed text ends with it, and return the non-empty text before.
fn take_until(s: &[char], pos: usize, end: &str, single_line: bool) -> Parsed<Vec<char>> {
    let end: Vec<char> = end.chars().collect();
    let mut at = pos;
    let mut escaped = false;
    let mut matched = 0;
    while let Some(&ch) = s.get(at) {
        if matched == end.len() {
            break;
        }
        if single_line && ch == '\n' {
            // The caller rejects text containing a newline; stop scanning.
            return None;
        }
        if escaped {
            escaped = false;
            matched = 0;
        } else if end[matched] == ch {
            matched += 1;
        } else {
            escaped = ch == '\\';
            matched = 0;
        }
        at += 1;
    }
    let consumed = &s[pos..at];
    if !consumed.ends_with(&end) || consumed.len() == end.len() {
        return None;
    }
    Some((consumed[..consumed.len() - end.len()].to_vec(), at))
}

fn delimited(s: &Source<'_>, pos: usize, open: &str, end: &'static str) -> Parsed<Vec<char>> {
    let start = literal(s, pos, open)?;
    if !s.closes(start, end, false) {
        return None;
    }
    take_until(s, start, end, false)
}

/// [`delimited`] where the reference rejects text containing a newline.
fn delimited_line(s: &Source<'_>, pos: usize, open: &str, end: &'static str) -> Parsed<Vec<char>> {
    let start = literal(s, pos, open)?;
    if !s.closes(start, end, true) {
        return None;
    }
    take_until(s, start, end, true)
}

fn monospace(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let start = literal(s, pos, "@")?;
    if !s.closes(start, "@", false) {
        return None;
    }
    let end = take_while_escaped(s, start, |ch| ch != '@');
    if end == start || s.get(end) != Some(&'@') {
        return None;
    }
    let inner = parse_paragraph(&s[start..end]);
    Some((Doc::Monospaced(Box::new(inner)), end + 1))
}

fn anchor(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let start = literal(s, pos, "#")?;
    let end = take_while_escaped(s, start, |ch| ch != '#' && !is_space(ch));
    if end == start || s.get(end) != Some(&'#') {
        return None;
    }
    Some((Doc::AName(s[start..end].iter().collect()), end + 1))
}

fn emphasis(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let start = literal(s, pos, "/")?;
    if !s.closes(start, "/", true) {
        return None;
    }
    let end = take_while_escaped(s, start, |ch| ch != '/' && ch != '\n');
    if end == start || s.get(end) != Some(&'/') || s[start..end].contains(&'\n') {
        return None;
    }
    let inner = parse_paragraph(&s[start..end]);
    Some((Doc::Emphasis(Box::new(inner)), end + 1))
}

fn bold(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (text, next) = delimited_line(s, pos, "__", "__")?;
    Some((Doc::Bold(Box::new(parse_paragraph(&text))), next))
}

fn math_inline(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (text, next) = delimited_line(s, pos, "\\(", "\\)")?;
    Some((Doc::MathInline(text.into_iter().collect()), next))
}

fn math_display(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (text, next) = delimited(s, pos, "\\[", "\\]")?;
    Some((Doc::MathDisplay(text.into_iter().collect()), next))
}

fn picture(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (text, next) = delimited_line(s, pos, "<<", ">>")?;
    let (uri, title) = make_labeled(&text);
    Some((
        Doc::Pic {
            uri,
            title: title.map(Text::new),
        },
        next,
    ))
}

fn angle_bracket_link(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (text, next) = delimited_line(s, pos, "<", ">")?;
    let (url, label) = make_labeled(&text);
    Some((
        Doc::Hyperlink {
            url,
            label: label.map(|label| Box::new(Doc::string(label))),
        },
        next,
    ))
}

fn auto_url(s: &[char], pos: usize) -> Parsed<Doc> {
    let after_scheme = ["http://", "https://", "ftp://"]
        .iter()
        .find_map(|scheme| literal(s, pos, scheme))?;
    let mut end = after_scheme;
    while s.get(end).is_some_and(|ch| !is_space(*ch)) {
        end += 1;
    }
    if end == after_scheme {
        return None;
    }
    let url: String = s[pos..end].iter().collect();
    let link = |url: String| Doc::Hyperlink { url, label: None };
    let doc = match url.chars().last() {
        Some(last) if ",.!?".contains(last) => {
            let mut trimmed = url;
            trimmed.pop();
            markup::append(link(trimmed), Doc::string(last))
        }
        _ => link(url),
    };
    Some((doc, end))
}

/// `makeLabeled`: strip, remove escapes, split at the first space.
fn make_labeled(text: &[char]) -> (String, Option<String>) {
    let stripped = strip(text);
    let unescaped = remove_escapes(stripped);
    match unescaped.iter().position(|ch| is_space(*ch)) {
        None => (unescaped.into_iter().collect(), None),
        Some(split) => {
            let label = &unescaped[split..];
            let label_start = label.iter().take_while(|ch| is_space(**ch)).count();
            (
                unescaped[..split].iter().collect(),
                Some(label[label_start..].iter().collect()),
            )
        }
    }
}

pub(super) fn strip(text: &[char]) -> &[char] {
    let start = text.iter().take_while(|ch| is_space(**ch)).count();
    let end = text.len()
        - text[start..]
            .iter()
            .rev()
            .take_while(|ch| is_space(**ch))
            .count();
    &text[start..end]
}

fn remove_escapes(text: &[char]) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    let mut chars = text.iter();
    while let Some(&ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(&escaped) => out.push(escaped),
                None => break,
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn encoded_char(s: &[char], pos: usize) -> Parsed<Doc> {
    let mut at = literal(s, pos, "&#")?;
    let mut value: i64 = 0;
    let digits_start;
    if matches!(s.get(at), Some('x' | 'X')) {
        at += 1;
        digits_start = at;
        while let Some(digit) = s.get(at).and_then(|ch| ch.to_digit(16)) {
            value = value.wrapping_mul(16).wrapping_add(i64::from(digit));
            at += 1;
        }
    } else {
        digits_start = at;
        while let Some(digit) = s.get(at).filter(|ch| ch.is_ascii_digit()) {
            value = value
                .wrapping_mul(10)
                .wrapping_add(i64::from(*digit as u8 - b'0'));
            at += 1;
        }
    }
    if at == digits_start || s.get(at) != Some(&';') {
        return None;
    }
    let text = match u32::try_from(value).ok().filter(|code| *code <= 0x10FFFF) {
        // Text cannot hold surrogates; the reference stores U+FFFD.
        Some(code) => Text::new(char::from_u32(code).unwrap_or('\u{FFFD}')),
        None => Text {
            text: "\u{FFFD}".into(),
            bad_code_point: Some(value),
        },
    };
    Some((Doc::Str(text), at + 1))
}

fn plain_string(s: &[char], pos: usize) -> Parsed<Doc> {
    let end = take_while_escaped(s, pos, |ch| !SPECIAL.contains(&ch));
    if end == pos {
        return None;
    }
    let mut out = String::with_capacity(end - pos);
    let mut chars = s[pos..end].iter();
    while let Some(&ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(&escaped) => out.push(escaped),
                None => out.push(ch),
            }
        } else {
            out.push(ch);
        }
    }
    Some((Doc::string(out), end))
}

fn special_char(s: &[char], pos: usize) -> Parsed<Doc> {
    let ch = *s.get(pos).filter(|ch| SPECIAL.contains(ch))?;
    Some((Doc::string(ch), pos + 1))
}

/// `"Module.Name"` links.
fn module_name(s: &[char], pos: usize) -> Parsed<Doc> {
    let start = literal(s, pos, "\"")?;
    let end = module_name_string(s, start)?;
    let close = literal(s, end, "\"")?;
    Some((
        Doc::Module {
            name: s[start..end].iter().collect(),
            label: None,
        },
        close,
    ))
}

/// Dot-separated constructor names with an optional `#anchor` or `\#anchor`.
fn module_name_string(s: &[char], pos: usize) -> Option<usize> {
    let mut at = conid(s, pos)?;
    while s.get(at) == Some(&'.') {
        at = conid(s, at + 1)?;
    }
    let anchor_start = literal(s, at, "#").or_else(|| literal(s, at, "\\#"));
    if let Some(mut anchor) = anchor_start {
        while s.get(anchor).is_some_and(|ch| *ch != '"' && !is_space(*ch)) {
            anchor += 1;
        }
        at = anchor;
    }
    Some(at)
}

fn conid(s: &[char], pos: usize) -> Option<usize> {
    let first = *s.get(pos)?;
    if !(is_alpha(first) && is_upper(first)) {
        return None;
    }
    let mut at = pos + 1;
    while s.get(at).is_some_and(|ch| is_alpha_num(*ch) || *ch == '_') {
        at += 1;
    }
    Some(at)
}

fn markdown_link_text(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (text, next) = delimited(s, pos, "[", "]")?;
    Some((parse_paragraph(strip(&text)), next))
}

fn markdown_link_target(s: &Source<'_>, pos: usize) -> Parsed<String> {
    let mut at = skip_horizontal_space(s, pos);
    if s.get(at) == Some(&'\n') {
        at = skip_horizontal_space(s, at + 1);
    }
    let (text, next) = delimited(s, at, "(", ")")?;
    let url = remove_escapes(&text);
    if url.iter().any(|ch| is_space(*ch)) {
        return None;
    }
    Some((url.into_iter().collect(), next))
}

fn skip_horizontal_space(s: &[char], mut pos: usize) -> usize {
    while s.get(pos).is_some_and(|ch| is_horizontal_space(*ch)) {
        pos += 1;
    }
    pos
}

/// `[label](url)` and `[label]("Module")`.
pub(super) fn markdown_link(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (label, after_label) = markdown_link_text(s, pos)?;
    if let Some((name, next)) = markdown_module_target(s, after_label) {
        return Some((
            Doc::Module {
                name,
                label: Some(Box::new(label)),
            },
            next,
        ));
    }
    let (url, next) = markdown_link_target(s, after_label)?;
    Some((
        Doc::Hyperlink {
            url,
            label: Some(Box::new(label)),
        },
        next,
    ))
}

fn markdown_module_target(s: &[char], pos: usize) -> Parsed<String> {
    let at = skip_horizontal_space(s, literal(s, pos, "(")?);
    let start = literal(s, at, "\"")?;
    let end = module_name_string(s, start)?;
    let at = skip_horizontal_space(s, literal(s, end, "\"")?);
    let close = literal(s, at, ")")?;
    Some((s[start..end].iter().collect(), close))
}

/// `![alt](url)`; the alt text is the label rendered as plain text.
fn markdown_image(s: &Source<'_>, pos: usize) -> Parsed<Doc> {
    let (label, after_label) = markdown_link_text(s, literal(s, pos, "!")?)?;
    let (uri, next) = markdown_link_target(s, after_label)?;
    let mut title = Text::default();
    plain_text(&label, &mut title);
    Some((
        Doc::Pic {
            uri,
            title: Some(title),
        },
        next,
    ))
}

/// haddock-library's `plainMarkup` with identifiers rendered with their
/// namespace and delimiters.
fn plain_text(doc: &Doc, out: &mut Text) {
    match doc {
        Doc::Empty
        | Doc::UnorderedList(_)
        | Doc::OrderedList(_)
        | Doc::DefList(_)
        | Doc::Pic { .. }
        | Doc::MathInline(_)
        | Doc::MathDisplay(_)
        | Doc::Property(_)
        | Doc::Examples(_)
        | Doc::Table(_) => {}
        Doc::Seq(items) => items.iter().for_each(|item| plain_text(item, out)),
        Doc::Str(text) => out.push(text.clone()),
        Doc::Paragraph(inner)
        | Doc::Emphasis(inner)
        | Doc::Monospaced(inner)
        | Doc::Bold(inner)
        | Doc::CodeBlock(inner) => plain_text(inner, out),
        Doc::Header { title, .. } => plain_text(title, out),
        Doc::Identifier(identifier) => {
            let mut text = String::new();
            text.extend(identifier.namespace);
            text.push(identifier.open);
            text.push_str(&identifier.name);
            text.push(identifier.close);
            out.push(Text::new(text));
        }
        Doc::Module { name, label } => match label {
            Some(label) => plain_text(label, out),
            None => out.push(Text::new(name.clone())),
        },
        Doc::Hyperlink { url, label } => match label {
            Some(label) => plain_text(label, out),
            None => out.push(Text::new(url.clone())),
        },
        Doc::AName(name) => out.push(Text::new(name.clone())),
    }
}

/// `'ident'`, `` `ident` ``, `v'value'`, `t'Type'`, `'(op)'`, qualified names.
fn identifier(s: &[char], pos: usize) -> Parsed<Doc> {
    let (namespace, open_at) = match s.get(pos) {
        Some(&ch @ ('v' | 't')) => (Some(ch), pos + 1),
        _ => (None, pos),
    };
    let open = *s.get(open_at).filter(|ch| matches!(ch, '\'' | '`'))?;
    let start = open_at + 1;
    for (length, rest) in wrapped(s, start) {
        if let Some(&close) = s.get(rest).filter(|ch| matches!(ch, '\'' | '`')) {
            let identifier = Identifier {
                namespace,
                open,
                name: s[start..start + length].iter().collect(),
                close,
            };
            return Some((Doc::Identifier(identifier), rest + 1));
        }
    }
    None
}

/// Candidate identifier lengths and the position after each, best first.
fn wrapped(s: &[char], start: usize) -> Vec<(usize, usize)> {
    let Some(&first) = s.get(start) else {
        return Vec::new();
    };
    match first {
        '(' if matches!(s.get(start + 1), Some(',' | ')')) => {
            let commas = s[start + 1..].iter().take_while(|ch| **ch == ',').count();
            let close = start + 1 + commas;
            if s.get(close) == Some(&')') {
                vec![(commas + 2, close + 1)]
            } else {
                Vec::new()
            }
        }
        '(' | '`' => {
            let closing = if first == '(' { ')' } else { '`' };
            general(s, start + 1)
                .into_iter()
                .filter(|(_, rest)| s.get(*rest) == Some(&closing))
                .map(|(length, rest)| (length + 2, rest + 1))
                .collect()
        }
        _ => general(s, start),
    }
}

/// A possibly qualified identifier or operator, longest candidate first.
fn general(s: &[char], start: usize) -> Vec<(usize, usize)> {
    let mut candidates = Vec::new();
    let mut at = start;
    let mut consumed = 0;
    let mut identifier_only = false;
    loop {
        if let Some((length, rest)) = ident_like(s, at) {
            match s.get(rest) {
                None => break,
                Some('`' | ')') => {
                    candidates.push((length + consumed, rest));
                    break;
                }
                Some('.') => {
                    consumed += length + 1;
                    identifier_only = false;
                    at = rest + 1;
                }
                Some('\'') => {
                    let run = s[rest..]
                        .iter()
                        .take_while(|ch| matches!(ch, '\'' | '`'))
                        .count();
                    let primes = run - 1;
                    let last_quote = rest + primes;
                    candidates.push((length + primes + consumed, last_quote));
                    consumed += length + primes + 1;
                    identifier_only = true;
                    at = last_quote + 1;
                }
                Some(_) => break,
            }
        } else if !identifier_only {
            let length = s[at..].iter().take_while(|ch| is_symbol(**ch)).count();
            if length > 0 {
                candidates.push((length + consumed, at + length));
            }
            break;
        } else {
            break;
        }
    }
    candidates.reverse();
    candidates
}

fn ident_like(s: &[char], at: usize) -> Option<(usize, usize)> {
    let first = *s.get(at)?;
    if !(is_alpha(first) || first == '_') {
        return None;
    }
    let mut end = at;
    while s.get(end).is_some_and(|ch| is_alpha_num(*ch) || *ch == '_') {
        end += 1;
    }
    while s.get(end) == Some(&'#') {
        end += 1;
    }
    Some((end - at, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str) -> Vec<char> {
        text.chars().collect()
    }

    fn ident(text: &str) -> Option<String> {
        match identifier(&chars(text), 0)?.0 {
            Doc::Identifier(identifier) => Some(identifier.name),
            _ => None,
        }
    }

    #[test]
    fn identifiers_take_the_longest_valid_candidate() {
        assert_eq!(
            ident("'Data.Map.lookup'").as_deref(),
            Some("Data.Map.lookup")
        );
        assert_eq!(ident("'foo'' x").as_deref(), Some("foo'"));
        assert_eq!(ident("'foo'bar' x").as_deref(), Some("foo'bar"));
        assert_eq!(ident("'(+)'").as_deref(), Some("(+)"));
        assert_eq!(
            ident("'(Data.List.\\\\)'").as_deref(),
            Some("(Data.List.\\\\)")
        );
        assert_eq!(ident("'(,,)'").as_deref(), Some("(,,)"));
        assert_eq!(ident("v'value'").as_deref(), Some("value"));
        assert_eq!(ident("'t ").as_deref(), None);
        assert_eq!(ident("'foo bar'").as_deref(), None);
    }

    #[test]
    fn take_until_keeps_reference_escape_quirks() {
        assert_eq!(
            take_until(&chars("a\\>>"), 0, ">>", false).map(|(text, _)| text),
            Some(chars("a\\"))
        );
        assert_eq!(take_until(&chars(">>"), 0, ">>", false), None);
        assert_eq!(take_until(&chars("abc"), 0, ">>", false), None);
        assert_eq!(take_until(&chars("a\nb>>"), 0, ">>", true), None);
        assert_eq!(
            take_until(&chars("a>>\nb"), 0, ">>", true),
            Some((chars("a"), 3))
        );
    }
}
