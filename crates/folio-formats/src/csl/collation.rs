//! Sort keys for text, close to the Unicode Collation Algorithm with
//! ignorable punctuation. Words are compared one at a time and case never
//! decides.

use icu_normalizer::DecomposingNormalizer;

/// Punctuation and symbols that are ignored unless the rest is equal, in
/// their collation order.
const IGNORED: &str = "_-‐‑–—―;:!¡?¿.…·‘‚„\"“”«»()[]{}§¶@*/\\&#%‰†‡•`´^¨°©®+±÷×<=>¬|¦~";

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct CollationKey {
    words: Vec<Word>,
}

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Word {
    letters: Vec<Letter>,
    marks: Vec<Vec<char>>,
    /// Places in [`IGNORED`], with the largest number for other characters.
    ignored: Vec<usize>,
}

/// Script order comes from the class, then the letter decides.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Letter {
    class: u8,
    letter: char,
    /// Set for letters that a language sorts after the letter they resemble.
    after: u8,
}

/// Letters that Nordic alphabets put at the end.
fn nordic(language: &str, letter: char) -> Option<u8> {
    let order = match language {
        "sv" | "fi" => ["å", "äæ", "öø"],
        "da" | "nb" | "nn" | "no" => ["æä", "øö", "å"],
        _ => return None,
    };
    order
        .iter()
        .position(|group| group.contains(letter))
        .and_then(|index| u8::try_from(index + 1).ok())
}

fn class(letter: char) -> u8 {
    if letter.is_numeric() {
        1
    } else if letter.is_alphabetic() {
        2
    } else {
        0
    }
}

fn expansion(letter: char) -> (&'static str, Option<char>) {
    match letter {
        'ß' => ("ss", None),
        'æ' => ("ae", Some(letter)),
        'œ' => ("oe", Some(letter)),
        'ø' => ("o", Some('\u{338}')),
        'ł' => ("l", Some('\u{335}')),
        'ð' => ("d", Some('\u{335}')),
        _ => ("", None),
    }
}

impl Word {
    fn push(&mut self, class: u8, letter: char, after: u8) {
        self.letters.push(Letter {
            class,
            letter,
            after,
        });
        self.marks.push(Vec::new());
    }
}

pub(super) fn key(text: &str, language: &str) -> CollationKey {
    let language = language.split('-').next().unwrap_or(language);
    let normalizer = DecomposingNormalizer::new_nfd();
    let mut result = CollationKey::default();
    let mut word = Word::default();
    let mut characters = text.chars().peekable();
    while let Some(mut character) = characters.next() {
        // Danish and Norwegian take "aa" for the letter that replaced it.
        if matches!(language, "da" | "nb" | "nn" | "no")
            && matches!(character, 'a' | 'A')
            && characters
                .next_if(|next| matches!(next, 'a' | 'A'))
                .is_some()
        {
            character = 'å';
        }
        if character.is_whitespace() || matches!(character, '\'' | '’' | ',') {
            if !word.ignored.is_empty() {
                result.words.push(std::mem::take(&mut word));
            }
            continue;
        }
        if let Some(position) = IGNORED.chars().position(|ignored| ignored == character) {
            word.ignored.push(position);
            continue;
        }
        word.ignored.push(usize::MAX);
        for letter in character.to_lowercase() {
            if let Some(after) = nordic(language, letter) {
                word.push(2, 'z', after);
                continue;
            }
            if letter == 'ü' && nordic(language, 'ö').is_some() {
                word.push(2, 'y', 0);
                word.marks
                    .last_mut()
                    .into_iter()
                    .for_each(|marks| marks.push('\u{308}'));
                continue;
            }
            if language == "es" && letter == 'ñ' {
                word.push(2, 'n', 1);
                continue;
            }
            let (letters, mark) = expansion(letter);
            if !letters.is_empty() {
                for letter in letters.chars() {
                    word.push(2, letter, 0);
                }
                if let (Some(mark), Some(marks)) = (mark, word.marks.last_mut()) {
                    marks.push(mark);
                }
                continue;
            }
            for part in normalizer.normalize_iter(std::iter::once(letter)) {
                if ('\u{300}'..='\u{36f}').contains(&part) {
                    if let Some(marks) = word.marks.last_mut() {
                        marks.push(part);
                    }
                } else {
                    word.push(class(part), part, 0);
                }
            }
        }
    }
    if !word.ignored.is_empty() {
        result.words.push(word);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(names: &[&str], language: &str) -> String {
        let mut names = names.to_vec();
        names.sort_by_cached_key(|name| key(name, language));
        names.join(" ")
    }

    #[test]
    fn order_matches_the_reference() {
        assert_eq!(
            sorted(&["ab", "Ab", "aB", "äb", "AB"], "en-US"),
            "ab Ab aB AB äb"
        );
        assert_eq!(
            sorted(
                &[
                    "a-b", "a’b", "a b", "ab", "a", "ac", "«ab»", "a:b", "a+b", "a;c"
                ],
                "en-US"
            ),
            "a a’b a b «ab» a-b a:b a+b ab a;c ac"
        );
        assert_eq!(
            sorted(
                &[
                    "$x", "Я", "α", "Øa", "Oz", "On", "10", "2", "Å", "Z", "Æ", "Af"
                ],
                "en"
            ),
            "$x 10 2 Å Æ Af Øa On Oz Z α Я"
        );
    }

    #[test]
    fn punctuation_decides_between_equal_words_before_the_next_word() {
        assert_eq!(
            sorted(&["Kim, Aa", "Kim. x", "Kim z", "Kim; bb", "Kim"], "en-US"),
            "Kim Kim, Aa Kim z Kim; bb Kim. x"
        );
    }

    #[test]
    fn languages_place_their_own_letters() {
        assert_eq!(sorted(&["Å", "Z", "Äb", "Ö", "Af"], "sv-SE"), "Af Z Å Äb Ö");
        assert_eq!(
            sorted(&["Üb", "Z", "Wa", "Yc", "Ya"], "sv-SE"),
            "Wa Ya Üb Yc Z"
        );
        assert_eq!(sorted(&["ñu", "nz", "o"], "es-ES"), "nz ñu o");
        assert_eq!(
            sorted(&["Åse", "Aalto", "Zorn", "Abel", "Østen"], "da-DK"),
            "Abel Zorn Østen Aalto Åse"
        );
    }
}
