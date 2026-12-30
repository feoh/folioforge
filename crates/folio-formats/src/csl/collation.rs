//! Sort keys for text, close to the Unicode Collation Algorithm with
//! ignorable punctuation. Words are compared one at a time and case never
//! decides.

use icu_normalizer::DecomposingNormalizer;

/// Punctuation and symbols that are ignored unless the rest is equal, in
/// their collation order.
const IGNORED: &str =
    "_-‐‑–—―;:!¡?¿・、。.…·‘‚„\"“”«»()[]{}「」『』§¶@*/\\&#%‰†‡•`´^¨°©®+±÷×<=>¬|¦~";

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct CollationKey {
    words: Vec<Word>,
}

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Word {
    letters: Vec<Letter>,
    marks: Vec<Vec<char>>,
    /// The form of each letter, from [`form`].
    forms: Vec<u8>,
    /// Places in [`IGNORED`], with the largest number for other characters.
    ignored: Vec<usize>,
}

/// A combining mark: those of Latin, Greek and Cyrillic, and the voicing marks
/// of kana.
fn is_mark(character: char) -> bool {
    matches!(character, '\u{300}'..='\u{36f}' | '\u{3099}' | '\u{309a}')
}

/// Kana, apart from the sign for a long vowel.
fn is_kana(character: char) -> bool {
    matches!(character, '\u{3041}'..='\u{3096}' | '\u{309d}' | '\u{30a1}'..='\u{30fa}' | '\u{30fd}')
}

/// The place of a character among those that sort as the same letter: the
/// plain one, wide ones and katakana, narrow katakana, and other variants such
/// as ① or ª. Case is not among them.
fn form(character: char) -> u8 {
    match character {
        '\u{ff01}'..='\u{ff5e}' | '\u{30a1}'..='\u{30fa}' => 1,
        '\u{ff61}'..='\u{ff9f}' => 2,
        '①'..='⓿' => 3,
        'ª' | 'º' | '²' | '³' | '¹' | '\u{2b0}'..='\u{2b8}' | '\u{2070}'..='\u{209c}' => 4,
        _ => 0,
    }
}

/// The hiragana for a katakana.
fn hiragana(character: char) -> char {
    match character {
        '\u{30a1}'..='\u{30f6}' => char::from_u32(u32::from(character) - 0x60).unwrap_or(character),
        _ => character,
    }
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
    // These repeat or lengthen the letter before them.
    if matches!(letter, '々' | 'ー' | 'ゝ' | 'ヽ') {
        0
    } else if letter.is_numeric() {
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
    fn push(&mut self, class: u8, letter: char, after: u8, form: u8) {
        self.letters.push(Letter {
            class,
            letter,
            after,
        });
        self.marks.push(Vec::new());
        self.forms.push(form);
    }
}

pub(super) fn key(text: &str, language: &str) -> CollationKey {
    let language = language.split('-').next().unwrap_or(language);
    let normalizer = DecomposingNormalizer::new_nfkd();
    let mut result = CollationKey::default();
    let mut word = Word::default();
    // Whether the word has any character, which need not leave a trace in it.
    let mut started = false;
    let mut after_kana = false;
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
            if std::mem::take(&mut started) {
                result.words.push(std::mem::take(&mut word));
            }
            after_kana = false;
            continue;
        }
        started = true;
        if let Some(position) = IGNORED.chars().position(|ignored| ignored == character) {
            word.ignored.push(position);
            continue;
        }
        // Japanese does not sort by kana, only by their voicing marks.
        if language == "ja" {
            let mut parts = normalizer.normalize_iter(std::iter::once(character));
            // A sign for a long vowel goes with the kana before it.
            let lengthens = after_kana && character == 'ー';
            after_kana = parts.next().is_some_and(is_kana);
            if after_kana || lengthens {
                word.marks.extend(parts.map(|mark| vec![mark]));
                continue;
            }
        }
        word.ignored.push(usize::MAX);
        // Japanese takes a wide form for the plain one.
        let form = match form(character) {
            1 | 2 if language == "ja" => 0,
            form => form,
        };
        for letter in character.to_lowercase() {
            if let Some(after) = nordic(language, letter) {
                word.push(2, 'z', after, form);
                continue;
            }
            if letter == 'ü' && nordic(language, 'ö').is_some() {
                word.push(2, 'y', 0, form);
                word.marks
                    .last_mut()
                    .into_iter()
                    .for_each(|marks| marks.push('\u{308}'));
                continue;
            }
            if language == "es" && letter == 'ñ' {
                word.push(2, 'n', 1, form);
                continue;
            }
            let (letters, mark) = expansion(letter);
            if !letters.is_empty() {
                for letter in letters.chars() {
                    word.push(2, letter, 0, form);
                }
                if let (Some(mark), Some(marks)) = (mark, word.marks.last_mut()) {
                    marks.push(mark);
                }
                continue;
            }
            for part in normalizer.normalize_iter(std::iter::once(letter)) {
                if part == '\u{2044}' {
                    // The bar of a fraction.
                } else if is_mark(part) {
                    if let Some(marks) = word.marks.last_mut() {
                        marks.push(part);
                    }
                } else {
                    for part in part.to_lowercase() {
                        let part = if part == '〇' { '0' } else { hiragana(part) };
                        word.push(class(part), part, 0, form);
                    }
                }
            }
        }
    }
    if started {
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
    fn kana_count_in_every_language_but_japanese() {
        let names = [
            "漢",
            "カ",
            "い",
            "が",
            "およそ 1999",
            "か",
            "あ",
            "１",
            "x",
            "10",
        ];
        assert_eq!(
            sorted(&names, "ja-JP"),
            "カ い か あ およそ 1999 が １ 10 x 漢"
        );
        assert_eq!(
            sorted(&names, "en-US"),
            "１ 10 x あ い およそ 1999 か カ が 漢"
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
