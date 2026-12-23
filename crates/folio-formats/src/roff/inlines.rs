//! Inline construction with the normalization of Pandoc's `Inlines` builder:
//! concatenation merges adjacent text, spacing, and like emphasis at the seam.
use super::lexer::{Font, Part};
use folio_core::model::{Attr, Inline};
use std::collections::VecDeque;

/// Put a sequence before another, merging the elements that meet at the seam.
fn prepend(mut left: Vec<Inline>, right: &mut VecDeque<Inline>) {
    let Some(last) = left.pop() else {
        return;
    };
    let Some(first) = right.pop_front() else {
        right.push_front(last);
        left.into_iter()
            .rev()
            .for_each(|inline| right.push_front(inline));
        return;
    };
    let merged = match (last, first) {
        (Inline::Space, Inline::Space) => Inline::Space,
        (Inline::Space | Inline::SoftBreak, Inline::SoftBreak)
        | (Inline::SoftBreak, Inline::Space) => Inline::SoftBreak,
        (Inline::Space | Inline::SoftBreak, Inline::LineBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => Inline::LineBreak,
        (Inline::Str(mut a), Inline::Str(b)) => {
            a.push_str(&b);
            Inline::Str(a)
        }
        (Inline::Emph(mut a), Inline::Emph(b)) => {
            a.extend(b);
            Inline::Emph(a)
        }
        (Inline::Strong(mut a), Inline::Strong(b)) => {
            a.extend(b);
            Inline::Strong(a)
        }
        (last, first) => {
            right.push_front(first);
            last
        }
    };
    right.push_front(merged);
    left.into_iter()
        .rev()
        .for_each(|inline| right.push_front(inline));
}

/// Right-associated concatenation, like `mconcat` over Pandoc `Inlines`.
pub(super) fn concat(pieces: Vec<Vec<Inline>>) -> Vec<Inline> {
    let mut result = VecDeque::new();
    for piece in pieces.into_iter().rev() {
        prepend(piece, &mut result);
    }
    result.into()
}

pub(super) fn join(pieces: Vec<Vec<Inline>>, separator: &[Inline]) -> Vec<Inline> {
    let mut separated = Vec::with_capacity(pieces.len() * 2);
    for (index, piece) in pieces.into_iter().enumerate() {
        if index > 0 {
            separated.push(separator.to_vec());
        }
        separated.push(piece);
    }
    concat(separated)
}

/// Split text into `Str` words and `Space`/`SoftBreak` runs.
pub(super) fn text(value: &str) -> Vec<Inline> {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let mut result = Vec::new();
    let mut word = String::new();
    let mut chars = value.chars().peekable();
    while let Some(character) = chars.next() {
        if is_space(character) {
            if !word.is_empty() {
                result.push(Inline::Str(std::mem::take(&mut word)));
            }
            let mut newline = matches!(character, '\r' | '\n');
            while let Some(next) = chars.next_if(|next| is_space(*next)) {
                newline |= matches!(next, '\r' | '\n');
            }
            result.push(if newline {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        } else {
            word.push(character);
        }
    }
    if !word.is_empty() {
        result.push(Inline::Str(word));
    }
    result
}

/// Drop leading and trailing `Space`/`SoftBreak` (not `LineBreak`).
pub(super) fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    while inlines.last().is_some_and(is_space) {
        inlines.pop();
    }
    let leading = inlines.iter().take_while(|inline| is_space(inline)).count();
    inlines.drain(..leading);
    inlines
}

/// Inlines for one line, starting from the regular font.
///
/// Font changes are grouped the way the reference reader groups them: at
/// each font change, every newly requested attribute (italic, bold,
/// monospace) extends until the first later font change that lacks it; the
/// longest such span is wrapped first (italic, then bold, then monospace on
/// ties) and its contents are processed with that attribute applied.
pub(super) fn line_parts_to_inlines(parts: &[Part]) -> Vec<Inline> {
    styled_span(Font::default(), Font::default(), parts)
}

#[derive(Clone, Copy)]
enum Attribute {
    Italic,
    Bold,
    Mono,
}

impl Attribute {
    fn get(self, font: Font) -> bool {
        match self {
            Self::Italic => font.italic,
            Self::Bold => font.bold,
            Self::Mono => font.mono,
        }
    }

    fn set(self, mut font: Font, value: bool) -> Font {
        match self {
            Self::Italic => font.italic = value,
            Self::Bold => font.bold = value,
            Self::Mono => font.mono = value,
        }
        font
    }
}

/// `font` is in effect at the start of `parts`; `applied` holds the
/// attributes already supplied by enclosing wrappers.
fn styled_span(applied: Font, mut font: Font, mut parts: &[Part]) -> Vec<Inline> {
    let mut pieces = Vec::new();
    while !parts.is_empty() {
        let mut chosen: Option<(Attribute, usize)> = None;
        for attribute in [Attribute::Italic, Attribute::Bold, Attribute::Mono] {
            if !attribute.get(font) || attribute.get(applied) {
                continue;
            }
            let end = parts
                .iter()
                .position(|part| matches!(part, Part::Font(next) if !attribute.get(*next)))
                .unwrap_or(parts.len());
            if chosen.is_none_or(|(_, longest)| end > longest) {
                chosen = Some((attribute, end));
            }
        }
        match chosen {
            Some((attribute, 0)) => font = attribute.set(font, false),
            Some((attribute, end)) => {
                let inner = styled_span(attribute.set(applied, true), font, &parts[..end]);
                pieces.push(match attribute {
                    Attribute::Italic => extract_spaces(inner, Inline::Emph),
                    Attribute::Bold => extract_spaces(inner, Inline::Strong),
                    Attribute::Mono => inner,
                });
                font = attribute.set(font, false);
                parts = &parts[end..];
            }
            None => {
                let end = parts
                    .iter()
                    .position(|part| matches!(part, Part::Font(_)))
                    .unwrap_or(parts.len());
                let run: String = parts[..end]
                    .iter()
                    .filter_map(|part| match part {
                        Part::Str(value) => Some(value.as_str()),
                        _ => None,
                    })
                    .collect();
                if !run.is_empty() {
                    pieces.push(if applied.mono {
                        vec![Inline::Code(Attr::empty(), run)]
                    } else {
                        text(&run)
                    });
                }
                if let Some(Part::Font(next)) = parts.get(end) {
                    font = *next;
                    parts = &parts[end + 1..];
                } else {
                    parts = &parts[end..];
                }
            }
        }
    }
    concat(pieces)
}

/// Wrap trimmed contents, keeping a leading/trailing space outside the
/// wrapper (Pandoc's `extractSpaces`).
pub(super) fn extract_spaces(inlines: Vec<Inline>, wrap: fn(Vec<Inline>) -> Inline) -> Vec<Inline> {
    let edge = |inline: Option<&Inline>| match inline {
        Some(Inline::Space) => vec![Inline::Space],
        Some(Inline::SoftBreak) => vec![Inline::SoftBreak],
        _ => Vec::new(),
    };
    let left = edge(inlines.first());
    let right = edge(inlines.last());
    concat(vec![left, vec![wrap(trim(inlines))], right])
}

/// Plain text of inlines; line breaks become newlines.
pub(super) fn stringify(inlines: &[Inline]) -> String {
    let mut out = String::new();
    stringify_into(inlines, &mut out);
    out
}

fn stringify_into(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Str(value) | Inline::Code(_, value) => out.push_str(value),
            Inline::Space | Inline::SoftBreak => out.push(' '),
            Inline::LineBreak => out.push('\n'),
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Link(_, inner, _)
            | Inline::Span(_, inner) => stringify_into(inner, out),
            _ => {}
        }
    }
}
