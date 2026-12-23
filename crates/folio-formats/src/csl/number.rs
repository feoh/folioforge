//! Numbers as CSL sees them: roman numerals, numeric content and page ranges.

use super::style::PageRange;

const ROMAN: [(i64, &str); 13] = [
    (1000, "m"),
    (900, "cm"),
    (500, "d"),
    (400, "cd"),
    (100, "c"),
    (90, "xc"),
    (50, "l"),
    (40, "xl"),
    (10, "x"),
    (9, "ix"),
    (5, "v"),
    (4, "iv"),
    (1, "i"),
];

/// Largest number written in roman numerals.
const MAX_ROMAN: i64 = 6000;

pub(super) fn to_roman(mut number: i64) -> Option<String> {
    if !(1..=MAX_ROMAN).contains(&number) {
        return None;
    }
    let mut roman = String::new();
    for (value, letters) in ROMAN {
        while number >= value {
            roman.push_str(letters);
            number -= value;
        }
    }
    Some(roman)
}

pub(super) fn from_roman(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 20 {
        return None;
    }
    let mut rest = text;
    let mut number = 0;
    for (value, letters) in ROMAN {
        while let Some(after) = rest.strip_prefix(letters) {
            number += value;
            rest = after;
        }
    }
    (rest.is_empty() && to_roman(number).as_deref() == Some(text)).then_some(number)
}

fn separates(character: char) -> bool {
    character.is_whitespace() || matches!(character, ',' | '-' | '–')
}

/// Words of a numeric variable, with the separators between them as words of
/// their own.
pub(super) fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let separator = separates(first);
        let end = rest
            .find(|c: char| separates(c) != separator)
            .unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        words.push(word);
        rest = tail;
    }
    words
}

/// True when a variable holds more than one number.
pub(super) fn is_plural(text: &str) -> bool {
    words(text)
        .iter()
        .filter(|word| word.contains(|c: char| c.is_ascii_digit()))
        .count()
        > 1
}

/// True when a locator names more than one place.
pub(super) fn is_plural_locator(text: &str) -> bool {
    text.contains(separates)
}

/// True for content made only of numbers with optional affixes, separated by
/// commas, hyphens or ampersands.
pub(super) fn is_numeric(text: &str) -> bool {
    text.split([',', '-', '–', '&']).all(|part| {
        let part = part.trim();
        part.chars().all(char::is_alphanumeric) && part.contains(|c: char| c.is_ascii_digit())
    })
}

/// Rewrite the ranges in a page variable or locator. Only a `format` other
/// than none changes the digits of the second number.
pub(super) fn page_ranges(text: &str, format: Option<PageRange>, delimiter: &str) -> String {
    text.split(',')
        .map(|item| {
            let content = item.trim();
            let (lead, tail) = match item.find(content) {
                Some(start) => (&item[..start], &item[start + content.len()..]),
                None => (item, ""),
            };
            format!("{lead}{}{tail}", page_range(content, format, delimiter))
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn page_range(text: &str, format: Option<PageRange>, delimiter: &str) -> String {
    let parts = text
        .split(['-', '–'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    match parts.as_slice() {
        [left, right] => {
            let right = format
                .and_then(|format| shorten(left, right, format))
                .unwrap_or_else(|| (*right).to_owned());
            format!("{left}{delimiter}{right}")
        }
        _ => text.to_owned(),
    }
}

/// Letters before a number and its digits.
fn split_affix(text: &str) -> Option<(&str, &str)> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let (prefix, digits) = text.split_at(start);
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then_some((prefix, digits))
}

fn shorten(left: &str, right: &str, format: PageRange) -> Option<String> {
    let (left_prefix, left) = split_affix(left)?;
    let (right_prefix, right) = split_affix(right)?;
    if right_prefix != left_prefix {
        return None;
    }
    // A shorter second number already leaves out the digits it shares.
    let full = if right.len() < left.len() {
        format!("{}{right}", &left[..left.len() - right.len()])
    } else {
        right.to_owned()
    };
    if left.len() != full.len() {
        return (format == PageRange::Expanded).then(|| format!("{left_prefix}{full}"));
    }
    let shared = left
        .bytes()
        .zip(full.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let differing = left
        .bytes()
        .zip(full.bytes())
        .filter(|(a, b)| a != b)
        .count();
    let changed = |minimum: usize| {
        let start = shared.min(full.len().saturating_sub(minimum));
        full[start..].to_owned()
    };
    let digits = match format {
        PageRange::Expanded => return Some(format!("{left_prefix}{full}")),
        PageRange::Minimal => changed(1),
        PageRange::MinimalTwo => changed(2),
        PageRange::Chicago15 | PageRange::Chicago16 => {
            let number: i64 = left.parse().ok()?;
            if left.len() < 3 || number % 100 == 0 {
                full.clone()
            } else if number % 100 < 10 {
                changed(1)
            } else if format == PageRange::Chicago15 && left.len() == 4 && differing >= 3 {
                full.clone()
            } else {
                changed(2)
            }
        }
    };
    Some(digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roman_numerals_round_trip_and_reject_irregular_ones() {
        for number in [1, 4, 9, 14, 40, 90, 400, 1999, 3999] {
            let roman = to_roman(number).unwrap();
            assert_eq!(from_roman(&roman), Some(number));
        }
        assert_eq!(from_roman("ivx"), None);
        assert_eq!(from_roman("iiii"), None);
        assert_eq!(to_roman(0), None);
        assert_eq!(to_roman(i64::MAX), None);
    }

    #[test]
    fn page_ranges_follow_the_style_format() {
        for (format, expected) in [
            (None, "101–108, 1100–1123, 2–9"),
            (Some(PageRange::Chicago16), "101–8, 1100–1123, 2–9"),
            (Some(PageRange::Expanded), "101–108, 1100–1123, 2–9"),
            (Some(PageRange::Minimal), "101–8, 1100–23, 2–9"),
            (Some(PageRange::MinimalTwo), "101–08, 1100–23, 2–9"),
        ] {
            assert_eq!(
                page_ranges("101-108, 1100-1123, 2-9", format, "–"),
                expected
            );
        }
        for (pages, expected) in [
            ("1496-500", "1496–1500"),
            ("1234-1334", "1234–334"),
            ("S101-S115", "S101–15"),
            ("A101-108", "A101–108"),
            ("101-108-110", "101-108-110"),
            ("iv-ix", "iv–ix"),
            ("505-17", "505–17"),
        ] {
            assert_eq!(
                page_ranges(pages, Some(PageRange::Chicago15), "–"),
                expected
            );
        }
    }

    #[test]
    fn numeric_content_allows_affixes_but_not_words() {
        for text in ["2", "2 & 3", "1a-4", "2nd", "L2"] {
            assert!(is_numeric(text), "{text}");
        }
        for text in ["", "second", "2nd edition", "a"] {
            assert!(!is_numeric(text), "{text}");
        }
    }
}
