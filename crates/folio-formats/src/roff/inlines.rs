//! Inline construction with the normalization of Pandoc's `Inlines` builder:
//! concatenation merges adjacent text, spacing, and like emphasis at the seam.
use super::lexer::{Font, Part};
use folio_core::model::{Attr, Inline};

/// Concatenate two sequences, merging the elements that meet at the seam.
fn append(mut left: Vec<Inline>, right: Vec<Inline>) -> Vec<Inline> {
    let mut right = right.into_iter();
    let Some(first) = right.next() else {
        return left;
    };
    let Some(last) = left.pop() else {
        let mut result = vec![first];
        result.extend(right);
        return result;
    };
    match (last, first) {
        (Inline::Space, Inline::Space) => left.push(Inline::Space),
        (Inline::Space | Inline::SoftBreak, Inline::SoftBreak)
        | (Inline::SoftBreak, Inline::Space) => left.push(Inline::SoftBreak),
        (Inline::Space | Inline::SoftBreak | Inline::LineBreak, Inline::LineBreak)
        | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => left.push(Inline::LineBreak),
        (Inline::Str(mut a), Inline::Str(b)) => {
            a.push_str(&b);
            left.push(Inline::Str(a));
        }
        (Inline::Emph(mut a), Inline::Emph(b)) => {
            a.extend(b);
            left.push(Inline::Emph(a));
        }
        (Inline::Strong(mut a), Inline::Strong(b)) => {
            a.extend(b);
            left.push(Inline::Strong(a));
        }
        (last, first) => {
            left.push(last);
            left.push(first);
        }
    }
    left.extend(right);
    left
}

/// Right-associated concatenation, like `mconcat` over Pandoc `Inlines`.
pub(super) fn concat(pieces: Vec<Vec<Inline>>) -> Vec<Inline> {
    pieces
        .into_iter()
        .rev()
        .fold(Vec::new(), |acc, piece| append(piece, acc))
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

/// Inlines for one line: each text run takes the font in effect, starting
/// from the regular font at the start of every line.
pub(super) fn line_parts_to_inlines(parts: &[Part]) -> Vec<Inline> {
    let mut pieces = Vec::new();
    let mut font = Font::default();
    let mut run = String::new();
    for part in parts {
        match part {
            Part::Str(value) => run.push_str(value),
            Part::Font(next) => {
                pieces.push(styled(&std::mem::take(&mut run), font));
                font = *next;
            }
            Part::MacroArg(_) => pieces.push(styled(&std::mem::take(&mut run), font)),
        }
    }
    pieces.push(styled(&run, font));
    concat(pieces)
}

fn styled(run: &str, font: Font) -> Vec<Inline> {
    if run.is_empty() {
        return Vec::new();
    }
    let mut inlines = if font.mono {
        vec![Inline::Code(Attr::empty(), run.to_owned())]
    } else {
        text(run)
    };
    if font.bold {
        inlines = extract_spaces(inlines, Inline::Strong);
    }
    if font.italic {
        inlines = extract_spaces(inlines, Inline::Emph);
    }
    inlines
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
