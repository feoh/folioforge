//! Locators at the start of a citation suffix, such as `, pp. 3-4 and more`.

use super::budget::Budget;
use super::markup::push_inline;
use super::rich_text;
use crate::layout::blocks::is_punctuation;
use folio_core::model::Inline;
use std::ops::Range;

/// Locator labels that Pandoc recognizes in a suffix, by their CSL term names.
pub(super) const LABELS: &[&str] = &[
    "book",
    "chapter",
    "column",
    "figure",
    "folio",
    "issue",
    "line",
    "note",
    "opus",
    "page",
    "paragraph",
    "part",
    "section",
    "sub-verbo",
    "verse",
    "volume",
];

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Locator {
    /// Term name of the label, or nothing when the locator has none.
    pub(super) label: Option<&'static str>,
    /// Spelling used for a label in the citation suffix, if it had one.
    pub(super) input_label: Option<String>,
    pub(super) text: String,
}

/// A character of the suffix with the inline it came from. A character
/// inside markup stands for no position where the suffix could be split.
struct Characters {
    characters: Vec<char>,
    /// Index of the top-level inline of each character.
    origins: Vec<usize>,
}

impl Characters {
    fn new(inlines: &[Inline]) -> Self {
        let mut result = Self {
            characters: Vec::new(),
            origins: Vec::new(),
        };
        for (index, inline) in inlines.iter().enumerate() {
            let text = match inline {
                Inline::Str(text) => text.clone(),
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => " ".into(),
                other => rich_text::render(std::slice::from_ref(other)),
            };
            for character in text.chars() {
                result.characters.push(character);
                result.origins.push(index);
            }
        }
        result
    }

    /// The inlines from `position` on.
    fn rest(&self, inlines: &[Inline], position: usize) -> Vec<Inline> {
        let Some(&origin) = self.origins.get(position) else {
            return Vec::new();
        };
        let mut rest = Vec::new();
        match &inlines[origin] {
            Inline::Str(_) => {
                let text = (position..self.characters.len())
                    .take_while(|index| self.origins[*index] == origin)
                    .map(|index| self.characters[index])
                    .collect::<String>();
                rest.push(Inline::Str(text));
            }
            other => rest.push(other.clone()),
        }
        rest.extend(inlines[origin + 1..].iter().cloned());
        rest
    }
}

fn is_space(character: char) -> bool {
    character.is_whitespace()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocatorUse {
    Citeproc,
    Writer,
}

/// Split a citeproc suffix into its locator and the text that follows.
pub(super) fn split(
    suffix: &[Inline],
    words: &[(String, &'static str)],
    preserve_english_page_label: bool,
) -> (Option<Locator>, Vec<Inline>) {
    split_with(
        suffix,
        words,
        LocatorUse::Citeproc,
        preserve_english_page_label,
    )
}

fn split_with(
    suffix: &[Inline],
    words: &[(String, &'static str)],
    locator_use: LocatorUse,
    preserve_english_page_label: bool,
) -> (Option<Locator>, Vec<Inline>) {
    let source = Characters::new(suffix);
    match find(
        &source.characters,
        words,
        locator_use,
        preserve_english_page_label,
    ) {
        Some((locator, place)) => (locator, source.rest(suffix, place.end)),
        None => (None, suffix.to_vec()),
    }
}

/// Boundaries inside one suffix string: each mark and space is its own piece.
fn piece_starts(text: &str) -> impl Iterator<Item = usize> {
    let mut in_word = false;
    std::iter::once(0).chain(text.char_indices().filter_map(move |(index, character)| {
        let word = !(is_punctuation(character) || is_space(character));
        let starts = index > 0 && !(in_word && word);
        in_word = word;
        starts.then_some(index)
    }))
}

/// Copy the text after a locator, preserving its breaks as separate inlines.
/// The caller has charged for copying the original suffix. Charge for each
/// additional node before allocating any of the pieces.
pub(super) fn pieces(inlines: &[Inline], budget: &Budget) -> Vec<Inline> {
    let mut extra = 0;
    for inline in inlines {
        if let Inline::Str(text) = inline {
            if !budget.spend(text.len() as u64) {
                return Vec::new();
            }
            extra += piece_starts(text).count() - 1;
        }
    }
    if !budget.hold((extra as u64).saturating_mul(size_of::<Inline>() as u64)) {
        return Vec::new();
    }
    let mut pieces = Vec::with_capacity(inlines.len() + extra);
    for inline in inlines {
        if let Inline::Str(text) = inline {
            let mut start = 0;
            for (index, end) in piece_starts(text).skip(1).chain([text.len()]).enumerate() {
                let piece = Inline::Str(text[start..end].to_owned());
                if index == 0 {
                    push_inline(&mut pieces, piece);
                } else {
                    pieces.push(piece);
                }
                start = end;
            }
        } else {
            push_inline(&mut pieces, inline.clone());
        }
    }
    pieces
}

/// The locator that starts a suffix, and its place there with any braces.
fn find(
    characters: &[char],
    words: &[(String, &'static str)],
    locator_use: LocatorUse,
    preserve_english_page_label: bool,
) -> Option<(Option<Locator>, Range<usize>)> {
    let mut start = 0;
    if characters.first() == Some(&',') {
        start = 1;
    }
    while characters.get(start).copied().is_some_and(is_space) {
        start += 1;
    }
    if characters.get(start) == Some(&'{') {
        let end = balanced(characters, start)?;
        let inner = &characters[start + 1..end - 1];
        let skipped = inner.iter().take_while(|c| is_space(**c)).count();
        let (label, input_label, offset) = match label(inner, skipped, words) {
            Some((label, next)) => {
                let input = inner[skipped..next].iter().collect::<String>();
                let input_label = preserve_label(label, &input, preserve_english_page_label);
                (Some(label), input_label, next)
            }
            None if inner.get(skipped).is_some_and(char::is_ascii_digit) => {
                (Some("page"), None, skipped)
            }
            None => (None, None, skipped),
        };
        let text = inner[offset..].iter().collect::<String>();
        let text = text.trim().to_owned();
        let locator = (!text.is_empty()).then_some(Locator {
            label,
            input_label,
            text,
        });
        return Some((locator, start..end));
    }
    let (label, input_label, first) = match label(characters, start, words) {
        Some((label, next)) => {
            let input = characters[start..next].iter().collect::<String>();
            let input_label = preserve_label(label, &input, preserve_english_page_label);
            (label, input_label, next)
        }
        None => ("page", None, start),
    };
    let needs_digit = label == "page" && first == start;
    let mut end = word(characters, first)?;
    if needs_digit && !characters[first..end].iter().any(char::is_ascii_digit) {
        return None;
    }
    let mut text = characters[first..end].iter().collect::<String>();
    loop {
        let mut next = end;
        let comma = characters.get(next) == Some(&',');
        if comma {
            next += 1;
        }
        while characters.get(next).copied().is_some_and(is_space) {
            next += 1;
        }
        if next == end {
            break;
        }
        let Some(after) = word(characters, next) else {
            break;
        };
        // Citeproc only counts Roman numerals after the label or in brackets.
        if locator_use == LocatorUse::Citeproc {
            let bracketed = matches!(characters[next], '(' | '[' | '{');
            if !bracketed && !characters[next..after].iter().any(char::is_ascii_digit) {
                break;
            }
        }
        text.push_str(if comma { ", " } else { " " });
        text.extend(&characters[next..after]);
        end = after;
    }
    let locator = Locator {
        label: Some(label),
        input_label,
        text: plain(&text),
    };
    Some((Some(locator), start..end))
}

/// Split a suffix by the English words for locators, for writers that have no
/// CSL locale.
fn split_english(suffix: &[Inline]) -> (Option<Locator>, Vec<Inline>) {
    const WORDS: [(&str, &str); 25] = [
        ("p.", "page"),
        ("pp.", "page"),
        ("page", "page"),
        ("pages", "page"),
        ("bk.", "book"),
        ("book", "book"),
        ("chap.", "chapter"),
        ("chapter", "chapter"),
        ("col.", "column"),
        ("fig.", "figure"),
        ("figure", "figure"),
        ("fol.", "folio"),
        ("no.", "issue"),
        ("l.", "line"),
        ("line", "line"),
        ("n.", "note"),
        ("op.", "opus"),
        ("para.", "paragraph"),
        ("¶", "paragraph"),
        ("pt.", "part"),
        ("sec.", "section"),
        ("section", "section"),
        ("§", "section"),
        ("v.", "verse"),
        ("vol.", "volume"),
    ];
    let words = WORDS.map(|(word, label)| (word.to_owned(), label));
    split_with(suffix, &words, LocatorUse::Writer, false)
}

/// A page locator at the start of a suffix, without its label, and the rest of
/// the suffix.
pub(crate) fn page_locator(suffix: &[Inline]) -> Option<(String, Vec<Inline>)> {
    match split_english(suffix) {
        (Some(locator), rest) if locator.label == Some("page") => Some((locator.text, rest)),
        _ => None,
    }
}

/// The locator at the start of a suffix as it is spelled there, without
/// braces, and the rest of the suffix. Org names more labels than CSL does.
pub(crate) fn org_locator(suffix: &[Inline]) -> Option<(String, Vec<Inline>)> {
    const WORDS: &str = "§|§§|¶|¶¶|bk.|bks.|book|chap.|chaps.|chapter|col.|cols.|column|fig.|\
        figs.|figure|fol.|fols.|folio|l.|ll.|line|n.|nn.|note|no.|nos.|number|op.|opus|p|p.|pp.|\
        page|para.|paras.|paragraph|pt.|pts.|part|sec.|secs.|section|s.v.|s.vv.|sub verbo|v.|vv.|\
        verse|vol.|vols.|volume";
    let words: Vec<_> = WORDS
        .split('|')
        .map(|word| (word.to_owned(), "locator"))
        .collect();
    let source = Characters::new(suffix);
    let (_, place) = find(&source.characters, &words, LocatorUse::Writer, false)?;
    let spelled = source.characters[place.clone()].iter().collect::<String>();
    let spelled = spelled
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .unwrap_or(&spelled);
    let spelled = plain(spelled).replace('\u{a0}', " ").trim().to_owned();
    Some((spelled, source.rest(suffix, place.end)))
}

/// The text of a locator word without the tags that markup in it left.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let (before, tag) = rest.split_at(start);
        plain.push_str(before);
        match tag.find('>') {
            Some(end) => rest = &tag[end + 1..],
            None => {
                plain.push_str(tag);
                rest = "";
            }
        }
    }
    plain.push_str(rest);
    plain
}

fn preserve_label(label: &'static str, input: &str, preserve: bool) -> Option<String> {
    let input = input.trim();
    (preserve
        && label == "page"
        && ["p.", "pp.", "page"]
            .iter()
            .any(|alias| input.eq_ignore_ascii_case(alias)))
    .then(|| input.to_owned())
}

/// The longest label word at a position, with the position after it.
fn label(
    characters: &[char],
    start: usize,
    words: &[(String, &'static str)],
) -> Option<(&'static str, usize)> {
    let mut best: Option<(&'static str, usize)> = None;
    for (word, label) in words {
        let length = word.chars().count();
        if length == 0 || best.is_some_and(|(_, end)| end - start >= length) {
            continue;
        }
        let Some(candidate) = characters.get(start..start + length) else {
            continue;
        };
        if !candidate
            .iter()
            .flat_map(|c| c.to_lowercase())
            .eq(word.chars())
        {
            continue;
        }
        let end = start + length;
        let mut next = end;
        while characters.get(next).copied().is_some_and(is_space) {
            next += 1;
        }
        let letter = word.chars().next_back().is_some_and(char::is_alphanumeric);
        if letter && next == end {
            continue;
        }
        best = Some((label, next));
    }
    let (label, end) = best?;
    let mut next = end;
    while characters.get(next).copied().is_some_and(is_space) {
        next += 1;
    }
    Some((label, next))
}

/// The end of the bracketed text that starts at a position.
fn balanced(characters: &[char], start: usize) -> Option<usize> {
    let mut expected = Vec::new();
    for (index, character) in characters.iter().enumerate().skip(start) {
        match character {
            '(' => expected.push(')'),
            '[' => expected.push(']'),
            '{' => expected.push('}'),
            ')' | ']' | '}' if expected.pop() != Some(*character) => return None,
            _ => {}
        }
        if expected.is_empty() {
            return Some(index + 1);
        }
    }
    None
}

/// The end of a locator word: a number, a roman numeral or a range of them.
fn word(characters: &[char], start: usize) -> Option<usize> {
    let mut end = start;
    while let Some(&character) = characters.get(end) {
        let next = characters.get(end + 1);
        match character {
            '(' | '[' | '{' => {
                let close = balanced(characters, end)?;
                let inner = &characters[end + 1..close - 1];
                if inner.iter().any(|c| is_space(*c)) || !is_locator(inner) {
                    break;
                }
                end = close;
            }
            '<' => {
                // Markup counts as part of the word when a number is inside.
                let close = (end..characters.len()).find(|index| characters[*index] == '>')?;
                end = close + 1;
            }
            '“' | '”' | '‘' => end += 1,
            '.' | '-' | '–'
                if next.is_some_and(|next| next.is_alphanumeric() || "([".contains(*next)) =>
            {
                end += 1;
            }
            '-' if next == Some(&'-') => end += 1,
            ':' => end += 1,
            _ if character.is_alphanumeric() => end += 1,
            _ => break,
        }
    }
    let text = &characters[start..end];
    (end > start && is_locator(text)).then_some(end)
}

fn is_locator(text: &[char]) -> bool {
    let markup = text.contains(&'<');
    text.iter().any(char::is_ascii_digit)
        || !markup
            && text
                .split(|character| !character.is_alphabetic())
                .any(is_roman)
}

fn is_roman(text: &[char]) -> bool {
    let text = text.iter().collect::<String>().to_lowercase();
    super::number::from_roman(&text).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csl::text_inlines;

    fn read(text: &str) -> String {
        let words = [
            ("p.".to_owned(), "page"),
            ("pp.".to_owned(), "page"),
            ("page".to_owned(), "page"),
            ("chap.".to_owned(), "chapter"),
            ("§".to_owned(), "section"),
        ];
        let suffix = text_inlines(text);
        let (locator, rest) = split(&suffix, &words, false);
        let rest = crate::layout::blocks::stringify(&rest);
        match locator {
            Some(locator) => format!(
                "{}<{}>{rest}",
                locator.label.unwrap_or_default(),
                locator.text
            ),
            None => format!("-{rest}"),
        }
    }

    #[test]
    fn locators_end_where_the_reference_ends_them() {
        for (suffix, expected) in [
            (", p. 3", "page<3>"),
            (" 33", "page<33>"),
            (", iv", "-, iv"),
            (", p. iv foo", "page<iv> foo"),
            (", p. 3, iv", "page<3>, iv"),
            (", pp. 33-35, 7 and more", "page<33-35, 7> and more"),
            (", chap. 2 and passim", "chapter<2> and passim"),
            (", p. 3 (4)", "page<3 (4)>"),
            (", p. 3 (4 5)", "page<3> (4 5)"),
            (", p. 3 (foo)", "page<3> (foo)"),
            (", p. ivx", "-, p. ivx"),
            (", p. 3 - 4", "page<3> - 4"),
            (", p. 3/4", "page<3>/4"),
            (", p. 3.", "page<3>."),
            (", p. 3 , 4", "page<3> , 4"),
            (", p. 3,4", "page<3, 4>"),
            (", {ii, A, D-Z}, with", "<ii, A, D-Z>, with"),
            (", {pp. iv, (xv)-(xvii)} with", "page<iv, (xv)-(xvii)> with"),
            (", {3}", "page<3>"),
            (", {}", "-"),
            (", §3", "section<3>"),
            (", {unclosed 3", "-, {unclosed 3"),
        ] {
            assert_eq!(read(suffix), expected, "{suffix}");
        }
    }

    #[test]
    fn page_locators_for_bibliography_writers_keep_roman_continuations() {
        let suffix = text_inlines(", p. 3, iv");
        assert_eq!(page_locator(&suffix), Some(("3, iv".into(), Vec::new())));
    }

    #[test]
    fn locator_suffix_pieces_are_charged_before_allocation() {
        let suffix = [Inline::Str("d-e.f".into())];
        let expected = ["d", "-", "e", ".", "f"].map(|text| Inline::Str(text.into()));
        let needed = super::super::budget::weight(&expected);
        let budget = Budget::new(u64::MAX, needed - 1);
        assert!(budget.inlines(&suffix));
        assert!(pieces(&suffix, &budget).is_empty());
        assert!(budget.check().is_err());

        let budget = Budget::new(u64::MAX, needed);
        assert!(budget.inlines(&suffix));
        assert_eq!(pieces(&suffix, &budget), expected);
        assert_eq!(budget.held(), needed);
        budget.check().unwrap();
    }
}
