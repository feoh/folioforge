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
    /// Before the title's last word, right after a sentence end: the word
    /// is lowered if capitalized and otherwise left alone.
    BeforeLastWord,
}

pub(super) fn sentence_case(mut inlines: Vec<Inline>) -> Vec<Inline> {
    protect(&mut inlines);
    let mut state = State::Start;
    let (body, last) = match inlines.split_last_mut() {
        Some((Inline::Str(text), body)) => (body, Some(text)),
        _ => (inlines.as_mut_slice(), None),
    };
    transform(body, &mut state);
    if let Some(text) = last {
        *text = transform_text(text, &mut state, true);
    }
    unprotect(&mut inlines);
    inlines
}

/// Mark the protected groups of a title whose case is kept.
pub(super) fn mark_protected(mut inlines: Vec<Inline>) -> Vec<Inline> {
    protect(&mut inlines);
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
            Inline::Str(text) => *text = transform_text(text, state, false),
            Inline::Space | Inline::SoftBreak => *state = after_char(*state, ' '),
            // A line break never starts a new sentence.
            Inline::LineBreak => *state = State::AfterWordEnd,
            Inline::Span(attr, children) if is_nocase(attr) => {
                // Inside a word the span stays protected but loses `nocase`.
                if *state == State::AfterWordChar {
                    *attr = Attr::empty();
                }
                advance(&super::latex::stringify(children), state)
            }
            Inline::SmallCaps(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children) => {
                advance(&super::latex::stringify(children), state);
            }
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
        c if is_word_break(c) => State::AfterWordEnd,
        _ if state == State::AfterSentenceEndingPunctuation => State::AfterWordChar,
        _ => state,
    }
}

/// Convert one string; `final_string` marks the title's last inline, whose
/// last word is handled as [`State::BeforeLastWord`] after a sentence end.
fn is_word_break(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '/' | '\u{2013}' | '\u{2014}')
}

fn transform_text(text: &str, state: &mut State, final_string: bool) -> String {
    // The last word starts after the final word break (space, hyphen,
    // slash or dash) of the title's last string.
    let last_word_start = final_string.then(|| {
        text.char_indices()
            .rfind(|&(_, c)| is_word_break(c))
            .map_or(0, |(index, c)| index + c.len_utf8())
    });
    let mut output = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if !c.is_alphanumeric() {
            *state = after_char(*state, c);
            output.push(c);
            continue;
        }
        let mut word = String::from(c);
        while let Some(&(_, next)) = chars.peek() {
            if !next.is_alphanumeric() {
                break;
            }
            word.push(next);
            chars.next();
        }
        if last_word_start.is_some_and(|start| index >= start) && *state == State::StartSentence {
            *state = State::BeforeLastWord;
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
