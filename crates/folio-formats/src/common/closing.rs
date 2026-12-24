//! Knowing beforehand that something opened cannot close. Trying each opening
//! mark up to the end of the text would take quadratic time.

use std::cell::RefCell;
use std::collections::HashMap;

/// Where marks occur last in one text.
#[derive(Clone, Debug, Default)]
pub(crate) struct LastMarks(RefCell<HashMap<String, Option<usize>>>);

impl LastMarks {
    /// Whether `mark` occurs in `text` at `start` or later. The text has to
    /// be the same each time.
    pub(crate) fn occurs_from(&self, text: &[char], mark: &str, start: usize) -> bool {
        self.occurs_where(text, mark, start, |_| true)
    }

    /// Whether `mark` occurs at `start` or later before a character, or the
    /// end, that `accepts` allows. Each mark needs the same condition each
    /// time.
    pub(crate) fn occurs_where(
        &self,
        text: &[char],
        mark: &str,
        start: usize,
        accepts: impl Fn(Option<char>) -> bool,
    ) -> bool {
        let mut last = self.0.borrow_mut();
        let last = last.entry(mark.to_owned()).or_insert_with(|| {
            let mark = mark.chars().collect::<Vec<_>>();
            (0..text.len()).rev().find(|at| {
                text[*at..].starts_with(&mark) && accepts(text.get(at + mark.len()).copied())
            })
        });
        last.is_some_and(|last| last >= start)
    }
}

/// All places of marks in one text. Looking for the next one from each opening
/// mark would take quadratic time.
#[derive(Clone, Debug, Default)]
pub(crate) struct MarkPlaces(RefCell<HashMap<&'static str, Vec<usize>>>);

impl MarkPlaces {
    /// The first place of `mark` in `text` at `start` or later. The text has
    /// to be the same each time.
    pub(crate) fn next(&self, text: &[char], mark: &'static str, start: usize) -> Option<usize> {
        let starts = |at: usize| {
            let mut found = text[at..].iter();
            mark.chars().all(|ch| found.next() == Some(&ch))
        };
        self.next_where(text.len(), mark, start, starts)
    }

    /// The first place at `start` or later that `is_place` accepts, in a text
    /// of this length. Each name needs the same condition each time.
    pub(crate) fn next_where(
        &self,
        length: usize,
        name: &'static str,
        start: usize,
        is_place: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let mut places = self.0.borrow_mut();
        let places = places
            .entry(name)
            .or_insert_with(|| (0..length).filter(|at| is_place(*at)).collect());
        let next = places.partition_point(|place| *place < start);
        places.get(next).copied()
    }

    /// The first place of any of these marks.
    pub(crate) fn next_of(
        &self,
        text: &[char],
        marks: &[&'static str],
        start: usize,
    ) -> Option<usize> {
        marks
            .iter()
            .filter_map(|mark| self.next(text, mark, start))
            .min()
    }
}

/// The part of a text in which no mail address starts. The words before the
/// `@` run together to the same end from wherever they are entered, so what
/// fails once fails up to there.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AddressFree {
    text: usize,
    start: usize,
    end: usize,
}

impl AddressFree {
    /// Whether an address may start at `at` in the text numbered `text`.
    pub(crate) fn allows(self, text: usize, at: usize) -> bool {
        self.text != text || !(self.start..self.end).contains(&at)
    }

    /// Record that the words from `start` to `end` lead to no address.
    pub(crate) fn exclude(&mut self, text: usize, start: usize, end: usize) {
        *self = Self { text, start, end };
    }
}

#[cfg(test)]
mod tests {
    use super::{LastMarks, MarkPlaces};

    #[test]
    fn the_next_mark_is_found_from_any_place() {
        let text = "a|b]]c|".chars().collect::<Vec<_>>();
        let places = MarkPlaces::default();
        assert_eq!(places.next(&text, "]]", 0), Some(3));
        assert_eq!(places.next(&text, "]]", 4), None);
        assert_eq!(places.next_of(&text, &["|", "]]"], 2), Some(3));
        assert_eq!(places.next_of(&text, &["|", "]]"], 4), Some(6));
    }

    #[test]
    fn marks_are_found_up_to_their_last_place() {
        let text = "a == b == c==".chars().collect::<Vec<_>>();
        let marks = LastMarks::default();
        assert!(marks.occurs_from(&text, "==", 11));
        assert!(!marks.occurs_from(&text, "==", 12));
        assert!(!marks.occurs_from(&text, "x", 0));
        let spaced = LastMarks::default();
        let before_space = |next: Option<char>| next == Some(' ');
        assert!(spaced.occurs_where(&text, "==", 7, before_space));
        assert!(!spaced.occurs_where(&text, "==", 8, before_space));
    }
}
