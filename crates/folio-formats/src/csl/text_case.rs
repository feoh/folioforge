//! The `text-case` attribute, applied to inlines.

pub(super) use super::style::TextCase;
use crate::layout::blocks::stringify;
use crate::tiki::identifiers::is_alpha_num;
use folio_core::model::Inline;

/// Words that stay lowercase in title case unless they start or end a title.
const SMALL_WORDS: [&str; 61] = [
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
    "at",
    "before",
    "behind",
    "below",
    "beneath",
    "beside",
    "between",
    "beyond",
    "but",
    "by",
    "ca",
    "despite",
    "down",
    "during",
    "except",
    "for",
    "from",
    "in",
    "inside",
    "into",
    "like",
    "minus",
    "near",
    "nor",
    "of",
    "off",
    "on",
    "onto",
    "or",
    "over",
    "per",
    "plus",
    "since",
    "so",
    "than",
    "the",
    "through",
    "till",
    "to",
    "toward",
    "towards",
    "under",
    "underneath",
    "until",
    "up",
    "upon",
    "van",
    "versus",
    "via",
];
const MORE_SMALL_WORDS: [&str; 5] = ["von", "with", "within", "without", "yet"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    /// Before the first word of the text.
    Start,
    /// Before the first word of a later sentence.
    SentenceStart,
    /// After punctuation that ends a sentence when a space follows it.
    AfterStop,
    /// After an apostrophe inside a word.
    AfterApostrophe,
    /// Directly after a letter.
    InWord,
    /// After other punctuation that directly follows a word.
    Attached,
    Middle,
}

impl State {
    /// Whether nothing separates the next letter from the text before it.
    fn is_attached(self) -> bool {
        matches!(
            self,
            Self::InWord | Self::Attached | Self::AfterApostrophe | Self::AfterStop
        )
    }
}

/// Change the case of a text. `ends` tells whether it may hold the last word.
pub(super) fn apply(
    case: TextCase,
    mut inlines: Vec<Inline>,
    english: bool,
    ends: bool,
) -> Vec<Inline> {
    if case == TextCase::Title && !english {
        return inlines;
    }
    let last = last_word(&inlines).filter(|_| ends);
    let mut state = State::Start;
    for (index, inline) in inlines.iter_mut().enumerate() {
        let last = last.and_then(|(at, offset)| (at == index).then_some(offset));
        transform(case, inline, &mut state, last);
    }
    inlines
}

/// The top-level string that holds the last word, and where the word starts.
fn last_word(inlines: &[Inline]) -> Option<(usize, usize)> {
    for (index, inline) in inlines.iter().enumerate().rev() {
        match inline {
            Inline::Str(text) => {
                if let Some(end) = text.rfind(is_alpha_num) {
                    let start = text[..end]
                        .rfind(|c: char| !is_alpha_num(c))
                        .map_or(0, |at| {
                            at + text[at..].chars().next().map_or(1, char::len_utf8)
                        });
                    return Some((index, start));
                }
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => {}
            _ => return None,
        }
    }
    None
}

fn transform(case: TextCase, inline: &mut Inline, state: &mut State, last: Option<usize>) {
    match inline {
        Inline::Str(text) => *text = transform_text(case, text, state, last),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => space(state),
        Inline::Span(attr, children) => {
            if attr.classes.iter().any(|class| class == "nocase") {
                pass_over(case, children, state);
            } else {
                transform_all(case, children, state);
            }
        }
        Inline::Emph(children)
        | Inline::Underline(children)
        | Inline::Strong(children)
        | Inline::Strikeout(children)
        | Inline::Quoted(_, children)
        | Inline::Cite(_, children)
        | Inline::Link(_, children, _)
        | Inline::Image(_, children, _) => transform_all(case, children, state),
        Inline::Superscript(children)
        | Inline::Subscript(children)
        | Inline::SmallCaps(children) => pass_over(case, children, state),
        // Raw markup is no text.
        Inline::RawInline(..) => {}
        Inline::Code(..) | Inline::Math(..) | Inline::Note(_) => *state = State::Middle,
    }
}

/// Read a text that keeps its case. What follows it depends on how it ends.
fn pass_over(case: TextCase, inlines: &[Inline], state: &mut State) {
    transform_text(case, &stringify(inlines), state, None);
    // Unlike other markup, this does not join the letters around it to a word.
    if *state == State::InWord {
        *state = State::Attached;
    }
}

fn transform_all(case: TextCase, inlines: &mut [Inline], state: &mut State) {
    for inline in inlines {
        transform(case, inline, state, None);
    }
}

fn space(state: &mut State) {
    *state = match state {
        State::SentenceStart | State::AfterStop => State::SentenceStart,
        _ => State::Middle,
    };
}

fn transform_text(case: TextCase, text: &str, state: &mut State, last: Option<usize>) -> String {
    let mut output = String::with_capacity(text.len());
    let mut position = 0;
    // The last word starts a sentence only after a space inside its string.
    let mut spaced = false;
    while let Some(first) = text[position..].chars().next() {
        let rest = &text[position..];
        if is_alpha_num(first) {
            let end = rest.find(|c: char| !is_alpha_num(c)).unwrap_or(rest.len());
            let word = &rest[..end];
            // Markup inside a word does not start another.
            if position == 0 && *state == State::InWord && !changes_word_parts(case) {
                output.push_str(word);
            } else {
                let last = last == Some(position);
                output.push_str(&word_case(case, word, *state, last, last && !spaced));
            }
            *state = State::InWord;
            position += end;
            continue;
        }
        output.push(first);
        *state = match first {
            '’' | '\'' if *state == State::InWord => State::AfterApostrophe,
            '.' | '?' | '!' | ':' => State::AfterStop,
            _ if first.is_whitespace() => {
                spaced = true;
                space(state);
                *state
            }
            '-' | '/' | '–' | '—' => State::Middle,
            _ if *state == State::AfterStop && is_symbol(first) => *state,
            _ if state.is_attached() => State::Attached,
            _ if matches!(state, State::Start | State::SentenceStart) => *state,
            _ => State::Middle,
        };
        position += first.len_utf8();
    }
    output
}

/// Whether a character is a symbol, not punctuation. A sentence that ends
/// before one still ends there.
fn is_symbol(character: char) -> bool {
    matches!(
        character,
        '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '~'
            | '¢'..='¦' | '¨' | '©' | '¬' | '®'..='±' | '´' | '¸' | '×' | '÷'
            | '\u{20a0}'..='\u{20c0}' | '\u{2100}'..='\u{2bff}'
    )
}

/// Whether the case also applies to the part of a word that follows markup.
fn changes_word_parts(case: TextCase) -> bool {
    matches!(
        case,
        TextCase::Lowercase | TextCase::Uppercase | TextCase::Sentence
    )
}

fn word_case(case: TextCase, word: &str, state: State, last: bool, alone: bool) -> String {
    let letter = word.chars().nth(1).is_none();
    // A period without following whitespace can keep a one-letter abbreviation joined.
    // A single letter that ends a text does not start a sentence, and in
    // sentence case no last word does, unless its string has words before it.
    let stays = alone && (letter || case == TextCase::Sentence);
    let starts = state == State::Start || (state == State::SentenceStart && !stays);
    // Only title case changes words with digits or with letters without case,
    // such as the ordinal nᵒ.
    let mut letters = word.chars();
    let has_case = letters
        .next()
        .is_some_and(|first| first.is_uppercase() || is_small_letter(first))
        && letters.all(is_small_letter);
    let mixed = case != TextCase::Title && !has_case;
    match case {
        TextCase::CapitalizeFirst | TextCase::CapitalizeAll | TextCase::Sentence if mixed => {
            word.to_owned()
        }
        TextCase::Lowercase => word.to_lowercase(),
        TextCase::Uppercase => word.to_uppercase(),
        TextCase::CapitalizeFirst if state == State::Start => capitalized(word),
        TextCase::CapitalizeAll if !state.is_attached() => capitalized(word),
        TextCase::Sentence if starts => capitalized(word),
        TextCase::Sentence if is_capitalized(word) => word.to_lowercase(),
        TextCase::Title
            if starts || (!state.is_attached() && !letter && (last || !is_small(word))) =>
        {
            capitalized(word)
        }
        _ => word.to_owned(),
    }
}

fn is_small(word: &str) -> bool {
    SMALL_WORDS.contains(&word) || MORE_SMALL_WORDS.contains(&word)
}

/// A word whose only capital is its first letter.
fn is_capitalized(word: &str) -> bool {
    let mut characters = word.chars();
    characters.next().is_some_and(char::is_uppercase) && characters.all(is_small_letter)
}

/// Whether a character is a lowercase letter (general category Ll). Modifier
/// letters, ordinal indicators and small Roman numerals are not.
fn is_small_letter(character: char) -> bool {
    character.is_lowercase()
        && !matches!(
            character,
            'ª' | 'º' | '\u{2b0}'..='\u{2b8}' | '\u{2c0}'..='\u{2c1}' | '\u{2e0}'..='\u{2e4}'
                | '\u{345}' | '\u{37a}' | '\u{10fc}' | '\u{1d2c}'..='\u{1d6a}' | '\u{1d78}'
                | '\u{1d9b}'..='\u{1dbf}' | '\u{2071}' | '\u{207f}' | '\u{2090}'..='\u{209c}'
                | '\u{2170}'..='\u{217f}' | '\u{24d0}'..='\u{24e9}' | '\u{2c7c}'..='\u{2c7d}'
                | '\u{a69c}'..='\u{a69d}' | '\u{a770}' | '\u{a7f2}'..='\u{a7f4}'
                | '\u{a7f8}'..='\u{a7f9}' | '\u{ab5c}'..='\u{ab5f}' | '\u{ab69}'
                | '\u{10780}'..='\u{107ba}' | '\u{1e030}'..='\u{1e06d}'
        )
}

/// Whether a character is a capital with a small letter in it (Lt).
fn is_titlecase(character: char) -> bool {
    matches!(
        character,
        'ǅ' | 'ǈ' | 'ǋ' | 'ǲ' | '\u{1f88}'..='\u{1f8f}' | '\u{1f98}'..='\u{1f9f}'
            | '\u{1fa8}'..='\u{1faf}' | '\u{1fbc}' | '\u{1fcc}' | '\u{1ffc}'
    )
}

/// Capitalize a word that has no capitals of its own.
fn capitalized(word: &str) -> String {
    let is_capital = |character: char| character.is_uppercase() || is_titlecase(character);
    if word.chars().any(is_capital) {
        return word.to_owned();
    }
    let mut characters = word.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

/// Capitalize the first letter of a text, as at the start of a footnote.
pub(super) fn capitalize_first(inlines: &mut [Inline]) {
    let mut state = State::Start;
    transform_all(TextCase::CapitalizeFirst, inlines, &mut state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csl::text_inlines;

    fn cased(case: TextCase, text: &str) -> String {
        let inlines = text_inlines(text);
        stringify(&apply(case, inlines, true, true))
    }

    #[test]
    fn title_case_keeps_small_words_and_mixed_case() {
        for (text, expected) in [
            (
                "in-between a-b well-known-the fox",
                "In-between a-b Well-Known-the Fox",
            ),
            ("foo in", "Foo In"),
            ("word: a", "Word: a"),
            ("it’s the l’eau can’t", "It’s the l’eau Can’t"),
            (
                "one. the two; the four! the five",
                "One. The Two; the Four! The Five",
            ),
            ("mcGregor eBay THE dog", "mcGregor eBay THE Dog"),
            ("(foo) the (bar)", "(Foo) the (Bar)"),
            ("3-d the d-day", "3-d the d-Day"),
        ] {
            assert_eq!(cased(TextCase::Title, text), expected);
        }
    }

    #[test]
    fn capitalize_all_keeps_single_letters_inside_abbreviations() {
        assert_eq!(
            cased(TextCase::CapitalizeAll, "see e.g. The Case and U.S. policy"),
            "See E.g. The Case And U.S. Policy"
        );
        assert_eq!(
            cased(TextCase::CapitalizeAll, "What? No Way"),
            "What? No Way"
        );
    }

    #[test]
    fn sentence_case_lowers_only_plainly_capitalized_words() {
        for (text, expected) in [
            (
                "The Quick Brown: A Story of McD DNA. Foo Bar",
                "The quick brown: A story of McD DNA. Foo bar",
            ),
            ("A BOOK ABOUT BIRDS", "A BOOK ABOUT BIRDS"),
            ("O’Neil And L’Eau X-Ray", "O’neil and l’eau x-ray"),
            ("I Am A Man 2Nd 1ST", "I am a man 2Nd 1ST"),
        ] {
            assert_eq!(cased(TextCase::Sentence, text), expected);
        }
    }

    #[test]
    fn sentence_case_lowers_a_capital_after_markup_inside_a_word() {
        let joined = |rest: &str| {
            let inlines = vec![
                Inline::Emph(vec![Inline::Str("H".into())]),
                Inline::Str(rest.into()),
            ];
            stringify(&apply(TextCase::Sentence, inlines, true, true))
        };
        assert_eq!(joined("Oo"), "Hoo");
        assert_eq!(joined("OO"), "HOO");
    }

    #[test]
    fn other_languages_have_no_title_case() {
        let inlines = apply(TextCase::Title, text_inlines("un livre rouge"), false, true);
        assert_eq!(stringify(&inlines), "un livre rouge");
    }
}
