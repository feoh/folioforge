//! Typographic quotes, dashes and ellipses in text, for the `smart`
//! extension. Quotes match within one run of text only.

use super::builder::{Inlines, is_space};
use super::parser::Parser;
use crate::math_ends::MathEnds;
use folio_core::model::{Inline, QuoteType};
use std::collections::HashSet;

const MAX_QUOTE_DEPTH: usize = 64;
/// Bytes read again after quotes that turned out not to close, per byte of
/// text.
const MAX_REREAD_FACTOR: usize = 32;

pub(super) fn read(parser: &Parser<'_>, text: &str) -> Inlines {
    let mut smart = Smart {
        parser,
        text,
        unclosed: HashSet::new(),
        budget: text.len().saturating_mul(MAX_REREAD_FACTOR),
        math_ends: MathEnds::new(text),
    };
    smart
        .content(0, None, 0)
        .map(|(inlines, _)| inlines)
        .unwrap_or_default()
}

struct Smart<'p, 'a, 't> {
    parser: &'p Parser<'a>,
    text: &'t str,
    /// Positions of opening quotes that nothing closes.
    unclosed: HashSet<usize>,
    budget: usize,
    math_ends: MathEnds,
}

/// Characters that may stand between a word and an opening quote.
fn is_symbol(character: char) -> bool {
    matches!(
        character,
        '\'' | '"' | '-' | '.' | '$' | '\\' | '‘' | '’' | '“' | '”'
    )
}

fn text(content: &str) -> Inline {
    Inline::Str(content.to_owned())
}

impl Smart<'_, '_, '_> {
    /// Read up to the closing quote, or to the end if there is none to look
    /// for. Returns the position after it.
    fn content(
        &mut self,
        start: usize,
        close: Option<char>,
        depth: usize,
    ) -> Option<(Inlines, usize)> {
        let mut inlines = Inlines::default();
        let mut position = start;
        let mut after_word = false;
        while let Some(character) = self.text[position..].chars().next() {
            let rest = &self.text[position..];
            let next = rest[character.len_utf8()..].chars().next();
            if close == Some(character)
                && (character == '"' || !next.is_some_and(char::is_alphanumeric))
            {
                return Some((inlines, position + 1));
            }
            let length = match character {
                '\'' | '"' => {
                    let opens = !after_word
                        && close != Some(character)
                        && next.is_some_and(|next| !is_space(next));
                    if opens && let Some((quoted, end)) = self.quoted(position, character, depth) {
                        inlines.push(quoted);
                        position = end;
                        continue;
                    }
                    inlines.push(text(match character {
                        '\'' => "\u{2019}",
                        _ if opens => "\u{201c}",
                        _ => "\u{201d}",
                    }));
                    after_word = false;
                    1
                }
                '-' => {
                    after_word = false;
                    let old = self.parser.has_extension("old_dashes");
                    let (dash, length) = if old && rest.starts_with("--") {
                        ("\u{2014}", 2)
                    } else if old && next.is_some_and(|next| next.is_ascii_digit()) {
                        ("\u{2013}", 1)
                    } else if rest.starts_with("---") {
                        ("\u{2014}", 3)
                    } else if rest.starts_with("--") {
                        ("\u{2013}", 2)
                    } else {
                        ("-", 1)
                    };
                    inlines.push(text(dash));
                    length
                }
                '.' if rest.starts_with("...") => {
                    after_word = false;
                    inlines.push(text("\u{2026}"));
                    3
                }
                _ if is_space(character) => {
                    after_word = false;
                    let length = rest.find(|next| !is_space(next)).unwrap_or(rest.len());
                    inlines.push_text(&rest[..length]);
                    length
                }
                _ => {
                    if let Some((math, length)) =
                        self.parser
                            .math_at(self.text, position, &mut self.math_ends)
                    {
                        after_word = false;
                        inlines.push(math);
                        length
                    } else {
                        after_word = !is_symbol(character);
                        let first = character.len_utf8();
                        let length = rest[first..]
                            .find(|next| !after_word || is_space(next) || is_symbol(next))
                            .map_or(rest.len(), |length| first + length);
                        inlines.push(text(&rest[..length]));
                        length
                    }
                }
            };
            position += length;
        }
        close.is_none().then_some((inlines, position))
    }

    fn quoted(&mut self, start: usize, quote: char, depth: usize) -> Option<(Inline, usize)> {
        if depth >= MAX_QUOTE_DEPTH || self.budget == 0 || self.unclosed.contains(&start) {
            return None;
        }
        let content = self
            .content(start + 1, Some(quote), depth + 1)
            .filter(|(content, _)| quote == '"' || !content.is_empty());
        let end = content.as_ref().map_or(self.text.len(), |(_, end)| *end);
        self.budget = self.budget.saturating_sub(end - start);
        let Some((content, end)) = content else {
            self.unclosed.insert(start);
            return None;
        };
        let kind = if quote == '"' {
            QuoteType::DoubleQuote
        } else {
            QuoteType::SingleQuote
        };
        Some((Inline::Quoted(kind, content.into_vec()), end))
    }
}
