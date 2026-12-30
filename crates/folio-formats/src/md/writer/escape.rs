//! Escaping rules and attribute syntax shared by the block and inline code.
use super::{Renderer, Variant};
use crate::layout::blocks::begins_with_ordered_marker;
use crate::layout::{Doc, Node, space};
use crate::tiki::identifiers::is_alpha_num;
use crate::writer::sanitize_terminal_text;
use folio_core::model::Attr;

/// Length of an ordered-list marker that starts the text.
pub(super) fn ordered_marker_length(source: &str) -> Option<usize> {
    let marker = source.split(' ').next()?;
    let label = marker
        .strip_prefix("(@")
        .or_else(|| marker.strip_prefix("(\\@"));
    if label.is_some_and(|label| {
        label.ends_with(')')
            && label[..label.len() - 1]
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
    }) {
        return Some(marker.len());
    }
    // A marker counts even when nothing follows it.
    let complete;
    let source = if marker.len() == source.len() {
        complete = format!("{source} ");
        &complete
    } else {
        source
    };
    begins_with_ordered_marker(source).then_some(marker.len())
}

pub(super) fn escape_marker(marker: &str) -> String {
    let mut out = String::new();
    for ch in marker.chars().filter(|ch| *ch != '\\') {
        if matches!(ch, '(' | ')' | '.') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// `{#id .class key="value"}`.
pub(super) fn attributes(attr: &Attr, prefix: &str) -> String {
    let mut parts = Vec::new();
    if !attr.identifier.is_empty() {
        parts.push(format!(
            "#{}",
            escape_attribute_component(&format!("{prefix}{}", attr.identifier))
        ));
    }
    for class in attr.classes.iter().filter(|class| !class.is_empty()) {
        parts.push(format!(".{}", escape_attribute_component(class)));
    }
    for (key, value) in &attr.key_values {
        let value = value.replace('\\', "\\\\").replace('"', "\\\"");
        parts.push(format!("{key}=\"{value}\""));
    }
    format!("{{{}}}", parts.join(" "))
}

fn escape_attribute_component(component: &str) -> String {
    component.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Attributes that may be broken over lines between their parts.
pub(super) fn breakable_attributes(attr: &Attr, prefix: &str) -> Doc {
    let mut out = Doc::default();
    let mut quoted = false;
    let mut word = String::new();
    let mut escaped = false;
    for ch in attributes(attr, prefix).chars() {
        quoted ^= ch == '"' && !escaped;
        escaped = ch == '\\' && !escaped;
        if ch == ' ' && !quoted {
            out.push(std::mem::take(&mut word));
            out.push(space());
        } else {
            word.push(ch);
        }
    }
    out.push(word);
    out
}

/// `{id: x, class: y, key: value}`.
pub(super) fn markua_attributes(attr: &Attr, prefix: &str) -> String {
    let mut parts = Vec::new();
    if !attr.identifier.is_empty() {
        parts.push(format!("id: {prefix}{}", attr.identifier));
    }
    for class in &attr.classes {
        parts.push(format!("class: {class}"));
    }
    for (key, value) in &attr.key_values {
        parts.push(
            if matches!(key.as_str(), "alt" | "title" | "caption") && !value.starts_with('"') {
                format!("{key}: \"{value}\"")
            } else {
                format!("{key}: {value}")
            },
        );
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("{{{}}}", parts.join(", "))
    }
}

/// Undo typographic characters that the `smart` extension restores.
pub(super) fn unsmart(text: &str, old_dashes: bool) -> String {
    let (en, em) = if old_dashes {
        ("-", "--")
    } else {
        ("--", "---")
    };
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201c}' | '\u{201d}' => out.push('"'),
            '\u{2013}' => out.push_str(en),
            '\u{2014}' => out.push_str(em),
            '\u{2026}' => out.push_str("..."),
            _ => out.push(ch),
        }
    }
    out
}

/// Remove `length` bytes from the start of the document's text.
pub(super) fn drop_text(contents: &mut Doc, mut length: usize) {
    for node in contents.nodes_mut() {
        let Node::Text(text) = node else {
            break;
        };
        let taken = length.min(text.len());
        text.drain(..taken);
        length -= taken;
        if length == 0 {
            break;
        }
    }
    contents
        .nodes_mut()
        .retain(|node| !matches!(node, Node::Text(text) if text.is_empty()));
}

impl Renderer<'_> {
    pub(super) fn escape(&self, source: &str) -> String {
        match self.variant {
            Variant::Markua => return escape_markua(source),
            Variant::Plain => return sanitize_terminal_text(source),
            Variant::Markdown | Variant::CommonMark => {}
        }
        let mut out = String::with_capacity(source.len());
        let mut previous = None;
        let mut rest = source;
        while let Some(ch) = rest.chars().next() {
            let after = &rest[ch.len_utf8()..];
            let next = after.chars().next();
            if ch == '!' && next == Some('[') {
                out.push_str("\\![");
                previous = next;
                rest = &after[1..];
                continue;
            }
            // Pandoc repeats up to two colons that follow an escaped `:::`.
            if ch == ':' && self.on("fenced_divs") && after.starts_with("::") {
                let tail = &after[2..];
                let run = tail.len() - tail.trim_start_matches(':').len();
                out.push_str("\\:::");
                out.push_str(&tail[..run]);
                previous = Some(':');
                rest = tail;
                continue;
            }
            if self.is_special(rest, previous) {
                match ch {
                    '<' | '>' if !self.angle_brackets => {
                        out.push_str(if ch == '<' { "&lt;" } else { "&gt;" });
                    }
                    _ => {
                        out.push('\\');
                        out.push(ch);
                    }
                }
            } else {
                out.push(ch);
            }
            previous = Some(ch);
            rest = after;
        }
        out
    }

    /// Whether the character that `rest` starts with needs an escape.
    fn is_special(&self, rest: &str, previous: Option<char>) -> bool {
        let mut chars = rest.chars();
        let Some(ch) = chars.next() else {
            return false;
        };
        let after = chars.as_str();
        let next = chars.next();
        let word = |ch: Option<char>| ch.is_some_and(is_alpha_num);
        match ch {
            '<' | '>' | '*' | '`' | '[' | ']' => true,
            '\\' => self.on("raw_tex") || !word(next),
            // With the space required, only what a space or the end follows
            // can open a heading.
            '#' => {
                previous.is_none()
                    && (!self.on("space_in_atx_header") || {
                        let tail = after.trim_start_matches('#');
                        tail.is_empty() || tail.starts_with([' ', '\t'])
                    })
            }
            '_' => {
                !(word(previous) && word(next))
                    || !(self.on("intraword_underscores") || self.variant == Variant::CommonMark)
            }
            '|' => self.on("pipe_tables"),
            '^' => self.on("superscript"),
            '~' => self.on("subscript") || (self.on("strikeout") && next == Some('~')),
            '$' => self.on("tex_math_dollars"),
            '\'' | '"' => self.smart,
            '-' => self.smart && next == Some('-'),
            '.' => self.smart && previous != Some('.') && after.starts_with(".."),
            '=' => self.on("mark") && next == Some('='),
            '@' => {
                self.on("citations")
                    && previous.is_none()
                    && next.is_some_and(|ch| is_alpha_num(ch) || matches!(ch, '_' | '{'))
            }
            '&' => crate::common::decode_entity(rest).is_some(),
            _ => false,
        }
    }
}

/// Markua breaks up doubled marks with a tilde and escapes nothing else.
fn escape_markua(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(ch, '*' | '-' | '/' | ',' | '^') && chars.next_if_eq(&ch).is_some() {
            out.extend(['~', ch, '~', ch]);
        } else {
            out.push(ch);
        }
    }
    out
}
