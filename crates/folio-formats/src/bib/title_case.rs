//! English title case for BibTeX titles.
//!
//! BibTeX styles lower the case of titles, so that words with capitals of
//! their own are protected with braces before the rest is capitalized.

use crate::layout::blocks::children_mut;
use folio_core::model::{Attr, Inline};

/// Words that stay lowercase inside a title.
const MINOR_WORDS: [&str; 80] = [
    "a",
    "about",
    "across",
    "after",
    "against",
    "along",
    "amid",
    "among",
    "an",
    "and",
    "around",
    "as",
    "aside",
    "at",
    "atop",
    "barring",
    "before",
    "behind",
    "below",
    "beneath",
    "beside",
    "besides",
    "between",
    "beyond",
    "but",
    "by",
    "de",
    "despite",
    "down",
    "during",
    "et",
    "except",
    "for",
    "from",
    "given",
    "in",
    "inside",
    "into",
    "like",
    "modulo",
    "near",
    "next",
    "nor",
    "of",
    "off",
    "on",
    "onto",
    "or",
    "out",
    "over",
    "per",
    "plus",
    "qua",
    "sans",
    "since",
    "so",
    "than",
    "the",
    "through",
    "throughout",
    "thru",
    "till",
    "to",
    "toward",
    "towards",
    "under",
    "underneath",
    "until",
    "up",
    "upon",
    "v",
    "van",
    "versus",
    "via",
    "von",
    "with",
    "within",
    "without",
    "yet",
    "à",
];

const COMPOUND_MARKS: [char; 4] = ['-', '/', '–', '—'];

pub(super) fn title_case(mut title: Vec<Inline>) -> Vec<Inline> {
    let first_is_text = matches!(title.first(), Some(Inline::Str(_)));
    protect(&mut title[usize::from(first_is_text)..]);
    let last_word = last_word(&title);
    let mut state = State {
        position: Position::Start,
        last_word: false,
    };
    for (index, inline) in title.iter_mut().enumerate() {
        let boundary = last_word.filter(|(at, _)| *at == index);
        let boundary = boundary.map(|(_, offset)| offset);
        state.last_word |= boundary == Some(0);
        capitalize(inline, &mut state, boundary);
    }
    title
}

/// Put words with a letter that is not lowercase into `nocase` spans.
fn protect(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::Str(text)
                if text
                    .chars()
                    .any(|ch| ch.is_alphabetic() && !ch.is_lowercase()) =>
            {
                let attr = Attr {
                    classes: vec!["nocase".to_owned()],
                    ..Attr::empty()
                };
                let text = std::mem::take(text);
                *inline = Inline::Span(attr, vec![Inline::Str(text)]);
            }
            other => {
                if let Some(children) = children_mut(other) {
                    protect(children);
                }
            }
        }
    }
}

/// Where the last word starts, if it is plain text: the index of its inline
/// and, for a space inside that inline, the byte offset of the space.
fn last_word(inlines: &[Inline]) -> Option<(usize, usize)> {
    let mut start = None;
    for (index, inline) in inlines.iter().enumerate().rev() {
        match inline {
            Inline::Space => return Some((index, 0)),
            Inline::Str(text) => match text.rfind(char::is_whitespace) {
                Some(offset) => return Some((index, offset)),
                None => start = Some((index, 0)),
            },
            _ => break,
        }
    }
    start
}

#[derive(Clone, Copy, PartialEq)]
enum Position {
    /// Before the first word.
    Start,
    InWord,
    WordStart,
    /// Directly after a mark that ends a sentence or an introduction.
    AfterStop,
    SentenceStart,
}

struct State {
    position: Position,
    /// After the last space of the title.
    last_word: bool,
}

impl State {
    fn space(&mut self, last: bool) {
        self.last_word = last;
        self.position = match self.position {
            Position::AfterStop => Position::SentenceStart,
            _ => Position::WordStart,
        };
    }

    fn takes_capital(&self, word: &str) -> bool {
        let single = word.chars().nth(1).is_none();
        match self.position {
            Position::InWord | Position::AfterStop => false,
            Position::Start => true,
            _ if self.last_word => !single,
            Position::SentenceStart => true,
            Position::WordStart => !single && !MINOR_WORDS.contains(&word),
        }
    }
}

fn capitalize(inline: &mut Inline, state: &mut State, last_space: Option<usize>) {
    match inline {
        Inline::Str(text) => *text = capitalize_text(text, state, last_space),
        Inline::Space => state.space(last_space.is_some()),
        Inline::SmallCaps(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children) => leave(children, state),
        Inline::Span(attr, children) if attr.classes.iter().any(|class| class == "nocase") => {
            leave(children, state);
        }
        other => {
            for child in children_mut(other).into_iter().flatten() {
                capitalize(child, state, None);
            }
        }
    }
}

/// Text that keeps its case still decides what the following text is.
fn leave(children: &[Inline], state: &mut State) {
    for child in &mut children.to_vec() {
        capitalize(child, state, None);
    }
}

fn capitalize_text(text: &str, state: &mut State, last_space: Option<usize>) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if first.is_alphanumeric() {
            let end = rest
                .find(|ch: char| !ch.is_alphanumeric())
                .unwrap_or(rest.len());
            let (word, tail) = rest.split_at(end);
            // Only a word that is not part of a compound counts as the last.
            state.last_word &= !tail.contains(COMPOUND_MARKS);
            if !word.chars().any(char::is_uppercase) && state.takes_capital(word) {
                output.extend(first.to_uppercase());
                output.push_str(&word[first.len_utf8()..]);
            } else {
                output.push_str(word);
            }
            state.position = Position::InWord;
            rest = tail;
            continue;
        }
        let offset = text.len() - rest.len();
        match first {
            _ if first.is_whitespace() => state.space(last_space == Some(offset)),
            '.' | '?' | '!' | ':' => state.position = Position::AfterStop,
            _ if COMPOUND_MARKS.contains(&first) => {
                state.position = Position::WordStart;
                state.last_word = false;
            }
            _ if state.position == Position::AfterStop => state.position = Position::InWord,
            _ => {}
        }
        output.push(first);
        rest = &rest[first.len_utf8()..];
    }
    output
}
