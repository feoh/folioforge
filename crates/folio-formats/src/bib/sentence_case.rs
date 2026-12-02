//! Conversion of English title-case titles to sentence case, as the
//! reference does for BibTeX titles.
//!
//! Brace groups (unattributed spans) are protected during the conversion.
//! Afterwards a protected span keeps the `nocase` class only if it contains a
//! word starting with a lowercase letter; otherwise its attributes are
//! cleared again. Small caps, code and math are left unchanged too.

use folio_core::model::{Attr, Inline};

const NOCASE: &str = "nocase";

#[derive(Clone, Copy, PartialEq)]
enum State {
    Start,
    StartSentence,
    AfterWordEnd,
    AfterWordChar,
    AfterSentenceEndingPunctuation,
    /// Before a final string: a capitalized word there is lowered even
    /// after sentence-ending punctuation.
    BeforeLastWord,
}

pub(super) fn sentence_case(mut inlines: Vec<Inline>) -> Vec<Inline> {
    protect(&mut inlines);
    let mut state = State::Start;
    let last_is_str = matches!(inlines.last(), Some(Inline::Str(_)));
    let split = inlines.len() - usize::from(last_is_str);
    let (body, last) = inlines.split_at_mut(split);
    transform(body, &mut state);
    if state == State::StartSentence {
        state = State::BeforeLastWord;
    }
    transform(last, &mut state);
    unprotect(&mut inlines);
    inlines
}

fn children_mut(inline: &mut Inline) -> Option<&mut Vec<Inline>> {
    match inline {
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children)
        | Inline::Quoted(_, children)
        | Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _)
        | Inline::Span(_, children) => Some(children),
        _ => None,
    }
}

fn protect(inlines: &mut [Inline]) {
    for inline in inlines {
        if let Some(children) = children_mut(inline) {
            protect(children);
        }
        if let Inline::Span(attr, _) = inline {
            if *attr == Attr::empty() {
                attr.classes.push(NOCASE.into());
            }
        }
    }
}

fn is_nocase(attr: &Attr) -> bool {
    attr.identifier.is_empty() && attr.key_values.is_empty() && attr.classes == [NOCASE]
}

fn unprotect(inlines: &mut [Inline]) {
    for inline in inlines {
        if let Some(children) = children_mut(inline) {
            unprotect(children);
        }
        if let Inline::Span(attr, children) = inline {
            if is_nocase(attr) && !has_lowercase_word(children) {
                *attr = Attr::empty();
            }
        }
    }
}

/// Whether a top-level string has a lowercase letter at its start or right
/// after a punctuation character.
fn has_lowercase_word(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| {
        let Inline::Str(text) = inline else {
            return false;
        };
        let mut at_word_start = true;
        for c in text.chars() {
            if is_punctuation(c) {
                at_word_start = true;
            } else {
                if at_word_start && c.is_lowercase() {
                    return true;
                }
                at_word_start = false;
            }
        }
        false
    })
}

/// Unicode punctuation (general categories P*), for the characters that
/// occur in bibliography text.
pub(super) fn is_punctuation(c: char) -> bool {
    matches!(
        c,
        '!' | '"' | '#' | '%' | '&' | '\'' | '(' | ')' | '*' | ',' | '-' | '.' | '/' | ':' | ';'
            | '?' | '@' | '[' | '\\' | ']' | '_' | '{' | '}'
            | '¡' | '§' | '«' | '¶' | '·' | '»' | '¿'
            | '\u{2010}'..='\u{2027}'
            | '\u{2030}'..='\u{2043}'
            | '\u{2045}'..='\u{2051}'
            | '\u{2053}'..='\u{205e}'
            | '\u{3001}'..='\u{3003}'
            | '\u{3008}'..='\u{3011}'
    )
}

fn transform(inlines: &mut [Inline], state: &mut State) {
    for inline in inlines {
        match inline {
            Inline::Str(text) => *text = transform_text(text, state),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => {
                *state = after_char(*state, ' ');
            }
            Inline::Span(attr, children) if is_nocase(attr) => {
                advance(&super::latex::stringify(children), state)
            }
            Inline::SmallCaps(children) => advance(&super::latex::stringify(children), state),
            Inline::Code(_, text) | Inline::Math(_, text) => advance(text, state),
            Inline::RawInline(..) | Inline::Note(_) => {}
            other => {
                if let Some(children) = children_mut(other) {
                    transform(children, state);
                }
            }
        }
    }
}

/// Track the state across protected text without changing it.
fn advance(text: &str, state: &mut State) {
    for c in text.chars() {
        *state = after_char(*state, c);
    }
}

fn after_char(state: State, c: char) -> State {
    match c {
        '.' | '?' | '!' | ':' => State::AfterSentenceEndingPunctuation,
        c if c.is_alphanumeric() => State::AfterWordChar,
        c if c.is_whitespace() => {
            if state == State::AfterSentenceEndingPunctuation {
                State::StartSentence
            } else {
                State::AfterWordEnd
            }
        }
        '-' | '/' | '\u{2013}' | '\u{2014}' => State::AfterWordEnd,
        _ if state == State::AfterSentenceEndingPunctuation => State::AfterWordChar,
        _ => state,
    }
}

fn transform_text(text: &str, state: &mut State) -> String {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !c.is_alphanumeric() {
            *state = after_char(*state, c);
            output.push(c);
            continue;
        }
        let mut word = String::from(c);
        while let Some(&next) = chars.peek() {
            if !next.is_alphanumeric() {
                break;
            }
            word.push(next);
            chars.next();
        }
        output.push_str(&sentence_case_word(*state, &word));
        *state = State::AfterWordChar;
    }
    output
}

fn is_capitalized(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(char::is_uppercase) && chars.all(char::is_lowercase)
}

fn sentence_case_word(state: State, word: &str) -> String {
    let at_start = matches!(state, State::Start | State::StartSentence);
    if is_capitalized(word) && !at_start {
        word.to_lowercase()
    } else if at_start && (is_capitalized(word) || word.chars().all(char::is_lowercase)) {
        let mut chars = word.chars();
        let first = chars.next().expect("words are not empty");
        let mut upper = first.to_uppercase();
        let first = match (upper.next(), upper.next()) {
            (Some(single), None) => single,
            _ => first,
        };
        std::iter::once(first).chain(chars).collect()
    } else {
        word.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Inline> {
        let mut inlines = Vec::new();
        for (index, word) in text.split(' ').enumerate() {
            if index > 0 {
                inlines.push(Inline::Space);
            }
            inlines.push(Inline::Str(word.into()));
        }
        inlines
    }

    #[test]
    fn capitalized_words_are_lowered_except_at_sentence_starts() {
        assert_eq!(
            sentence_case(words(
                "e.g. Foo Bar: Baz O’Neil X-Ray Foo2 iPhone ALLCAPS Hello.) There"
            )),
            words("E.g. Foo bar: Baz o’neil x-ray Foo2 iPhone ALLCAPS hello.) there")
        );
    }

    #[test]
    fn spans_are_protected_and_marked_nocase_only_with_lowercase_words() {
        let title = vec![
            Inline::Span(Attr::empty(), words("NASA")),
            Inline::Space,
            Inline::Span(Attr::empty(), words("Name of Thing")),
            Inline::Str("Next".into()),
        ];
        let result = sentence_case(title);
        assert_eq!(result[0], Inline::Span(Attr::empty(), words("NASA")));
        assert!(matches!(&result[2], Inline::Span(attr, _) if attr.classes == [NOCASE]));
        assert_eq!(result[3], Inline::Str("next".into()));
    }
}
