//! Marks for styled text, which take no room on the line.
//!
//! A mark turns a style on until its end mark. The layout closes the open
//! styles at each line end and opens them again before the text of the next
//! line, so that prefixes and padding stay plain. What a style looks like is
//! up to the writer, which replaces the marks in the finished text.

use super::Node;
use std::str::Chars;

// Marks are control characters, which writers of styled text replace in that of
// the document and, with `neutral`, in variables and templates.
const ON: char = '\u{1}';
const OFF: char = '\u{2}';
pub(crate) const RAW_START: char = '\u{3}';
pub(crate) const RAW_END: char = '\u{4}';
pub(crate) const PREFIX_START: char = '\u{5}';
pub(crate) const PREFIX_END: char = '\u{6}';
/// The end mark of a style.
pub(crate) const STYLE_END: &str = "\u{2}";

/// A style number follows its mark in this many digits, which are control
/// characters too.
const DIGITS: usize = 4;
const FIRST_DIGIT: u32 = 0x80;
const BASE: usize = 32;
pub(crate) const MAX_STYLES: usize = BASE.pow(DIGITS as u32);

/// The mark that turns on the style of this number.
pub(crate) fn start(number: usize) -> String {
    let digit = |place: usize| {
        let digit = number / BASE.pow(place as u32) % BASE;
        char::from_u32(FIRST_DIGIT + digit as u32).unwrap_or('\u{80}')
    };
    std::iter::once(ON)
        .chain((0..DIGITS).rev().map(digit))
        .collect()
}

/// Text of the user that cannot be read as marks.
pub(crate) fn neutral(text: &str) -> String {
    let visible = |ch| match ch {
        ON..=PREFIX_END => char::from_u32(0x2400 + ch as u32).unwrap_or(ch),
        ch => ch,
    };
    text.chars().map(visible).collect()
}

/// A part of marked text.
pub(crate) enum Piece {
    /// The number of the style that starts.
    Start(usize),
    End,
    /// A terminal sequence, without the marks around it.
    Raw(String),
    PrefixStart,
    PrefixEnd,
    Text(char),
}

impl Piece {
    pub(crate) fn push_to(&self, output: &mut String) {
        match self {
            Self::Start(number) => output.push_str(&start(*number)),
            Self::End => output.push(OFF),
            Self::Raw(raw) => {
                output.push(RAW_START);
                output.push_str(raw);
                output.push(RAW_END);
            }
            Self::PrefixStart => output.push(PREFIX_START),
            Self::PrefixEnd => output.push(PREFIX_END),
            Self::Text(ch) => output.push(*ch),
        }
    }
}

/// The parts of marked text, in order.
pub(crate) fn pieces(marked: &str) -> impl Iterator<Item = Piece> + '_ {
    let mut characters = marked.chars();
    std::iter::from_fn(move || {
        Some(match characters.next()? {
            ON => Piece::Start(number(&mut characters)),
            OFF => Piece::End,
            RAW_START => {
                let raw = characters.by_ref().take_while(|raw| *raw != RAW_END);
                Piece::Raw(raw.collect())
            }
            PREFIX_START => Piece::PrefixStart,
            PREFIX_END => Piece::PrefixEnd,
            ch => Piece::Text(ch),
        })
    })
}

fn number(characters: &mut Chars) -> usize {
    characters.take(DIGITS).fold(0, |number, digit| {
        number * BASE + (digit as usize).saturating_sub(FIRST_DIGIT as usize)
    })
}

/// The layout node for a piece of markup without width, which can be a mark.
pub(crate) fn node(text: String) -> Node {
    let mut parts = pieces(&text);
    match (parts.next(), parts.next()) {
        (Some(Piece::Start(number)), None) => Node::Style(Some(number)),
        (Some(Piece::End), None) => Node::Style(None),
        _ => {
            drop(parts);
            Node::Sized(0, text)
        }
    }
}

/// Whether a text without width is a terminal sequence or a mark of a prefix.
pub(crate) fn is_mark(text: &str) -> bool {
    text.starts_with([RAW_START, PREFIX_START, PREFIX_END])
}

/// Whether a text is nothing but marks of prefixes.
pub(super) fn is_prefix_mark(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|ch| matches!(ch, PREFIX_START | PREFIX_END))
}

pub(super) fn has_style(line: &str) -> bool {
    let is_digit = |ch: char| (FIRST_DIGIT..FIRST_DIGIT + BASE as u32).contains(&(ch as u32));
    line.split(ON)
        .skip(1)
        .any(|rest| rest.chars().take_while(|ch| is_digit(*ch)).count() >= DIGITS)
}

/// Text without the marks in it. Terminal sequences count as text.
pub(super) fn without_marks(marked: &str) -> String {
    let mut plain = String::with_capacity(marked.len());
    for piece in pieces(marked) {
        match piece {
            Piece::Text(ch) => plain.push(ch),
            Piece::Raw(raw) => plain.push_str(&raw),
            _ => {}
        }
    }
    plain
}

/// Make each line open and close its own styles.
pub(crate) fn balanced_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut open: Vec<usize> = Vec::new();
    let mut balanced = Vec::new();
    for line in lines {
        if open.is_empty() && !line.contains([ON, OFF]) {
            balanced.push(line.to_owned());
            continue;
        }
        let mut output: String = open.iter().map(|number| start(*number)).collect();
        for piece in pieces(line) {
            match piece {
                Piece::Start(number) => open.push(number),
                Piece::End => {
                    open.pop();
                }
                _ => {}
            }
            piece.push_to(&mut output);
        }
        output.extend(open.iter().map(|_| OFF));
        balanced.push(output);
    }
    balanced
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Justify, cat, nest, rect, space, width};

    #[test]
    fn marks_take_no_room_and_can_be_read_back() {
        for number in [0, 1, 31, 32, 70_000, MAX_STYLES - 1] {
            let mark = start(number);
            assert_eq!(width(&mark), 0);
            assert!(matches!(pieces(&mark).next(), Some(Piece::Start(found)) if found == number));
        }
    }

    #[test]
    fn control_characters_of_the_text_are_kept() {
        let doc = crate::layout::text("a\u{1}bcdef\u{2}\u{3}g");
        assert_eq!(doc.plain_text(), "a\u{1}bcdef\u{2}\u{3}g");
        assert_eq!(rect(Justify::Left, 9, &doc).render(None), doc.render(None));
    }

    #[test]
    fn styles_end_with_the_line() {
        let on = start(7);
        let styled = |text: &str| cat![node(start(7)), text, node(STYLE_END.into())];
        let doc = nest(2, cat![styled("a\nb"), space(), "c"]);
        let expected = format!("  {on}a\u{2}\n  {on}b\u{2} c");
        assert_eq!(doc.render(None), expected);
        assert_eq!(without_marks(&expected), "  a\n  b c");
        let block = rect(Justify::Right, 2, &styled("abc"));
        assert_eq!(
            block.render(None),
            format!("{on}ab\u{2}\n {on}c\u{2}").as_str()
        );
    }
}
