//! The `date` directive: the time of the conversion in the notation of
//! `strftime`, as Haskell's `formatTime` reads it.
use crate::{clock, repetition};
use std::time::Duration;

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// Digits of a second's fraction, down to picoseconds.
const FRACTION_DIGITS: usize = 12;
/// More than any date needs. A larger width is cut down to this.
const MAX_WIDTH: usize = 1000;

/// The current UTC time in this notation.
pub(super) fn now(format: &str) -> String {
    Moment::new(clock::now()).format(format)
}

struct Moment {
    time: Duration,
    /// Seconds since midnight.
    seconds: i64,
    year: i64,
    month: usize,
    day: i64,
    /// Counted from one.
    day_of_year: i64,
    /// Counted from zero for Monday.
    weekday: i64,
}

/// What stands between `%` and the letter.
#[derive(Clone, Copy, Default)]
struct Modifiers {
    flag: Option<char>,
    width: Option<usize>,
    /// `E`, which puts a colon into the time zone.
    alternate: bool,
}

impl Modifiers {
    /// Text, with its case changed and filled up on the left.
    fn text(self, text: &str) -> String {
        let text = match self.flag {
            Some('^') => text.to_uppercase(),
            Some('#') => text.to_lowercase(),
            _ => text.to_owned(),
        };
        let fill = if self.flag == Some('0') { '0' } else { ' ' };
        filled(&text, fill, self.width.unwrap_or(0))
    }

    /// A number that has this many digits unless something else is asked for.
    fn number(self, number: i64, digits: usize, fill: char) -> String {
        let fill = match self.flag {
            Some('0') => '0',
            Some('_' | '-') => ' ',
            _ => fill,
        };
        let digits = if self.flag == Some('-') { 0 } else { digits };
        filled(&number.to_string(), fill, self.width.unwrap_or(digits))
    }

    /// The offset of UTC, which is always zero.
    fn offset(self) -> String {
        let (digits, minutes) = if self.alternate { (2, ":00") } else { (4, "") };
        let hours = Self {
            width: self.width.map(|width| width.saturating_sub(minutes.len())),
            ..self
        };
        format!("+{}{minutes}", hours.number(0, digits, '0'))
    }

    /// The fraction of a second, with or without its point.
    fn fraction(self, nanoseconds: u32, point: &str) -> String {
        let digits = format!("{nanoseconds:09}000");
        let shown = digits.trim_end_matches('0');
        let is_cut = match self.flag {
            Some('-') => self.width.is_none(),
            Some('_' | '0') => false,
            _ => self.width.is_none() && !point.is_empty(),
        };
        if is_cut {
            let point = if shown.is_empty() { "" } else { point };
            return format!("{point}{shown}");
        }
        let width = self.width.unwrap_or(FRACTION_DIGITS);
        if width == 0 {
            return String::new();
        }
        let fill = if matches!(self.flag, Some('_' | '-')) {
            ' '
        } else {
            '0'
        };
        let mut out = point.to_owned();
        out.extend(
            shown
                .chars()
                .chain(std::iter::repeat(fill))
                .take(width.min(MAX_WIDTH)),
        );
        out
    }
}

fn filled(text: &str, fill: char, width: usize) -> String {
    let missing = width.min(MAX_WIDTH).saturating_sub(text.chars().count());
    let mut out: String = std::iter::repeat_n(fill, missing).collect();
    out.push_str(text);
    out
}

impl Moment {
    fn new(time: Duration) -> Self {
        let days = (time.as_secs() / 86_400) as i64;
        let (year, month, day) = clock::civil_date(days);
        let mut first_day = days;
        // 366 steps at most.
        while clock::civil_date(first_day - 1).0 == year {
            first_day -= 1;
        }
        Self {
            time,
            seconds: (time.as_secs() % 86_400) as i64,
            year,
            month: usize::from(month),
            day: i64::from(day),
            day_of_year: days - first_day + 1,
            // The first of January 1970 was a Thursday.
            weekday: (days + 3).rem_euclid(7),
        }
    }

    fn format(&self, format: &str) -> String {
        let mut out = String::new();
        let mut rest = format;
        while let Some((before, after)) = rest.split_once('%') {
            out.push_str(before);
            let flag = after
                .chars()
                .next()
                .filter(|ch| matches!(ch, '-' | '_' | '0' | '^' | '#'));
            let unflagged = &after[flag.map_or(0, char::len_utf8)..];
            let digits = unflagged.bytes().take_while(u8::is_ascii_digit).count();
            let (width, letters) = unflagged.split_at(digits);
            let alternate = letters.strip_prefix('E');
            let modifiers = Modifiers {
                flag,
                // Only a number that is too large fails to parse.
                width: (digits > 0).then(|| width.parse().unwrap_or(usize::MAX)),
                alternate: alternate.is_some(),
            };
            let mut chars = alternate.unwrap_or(letters).chars();
            let Some(letter) = chars.next() else {
                // Nothing follows, so that the text stays as it is.
                out.push('%');
                rest = after;
                break;
            };
            let field = self.field(letter, modifiers);
            // A width takes few letters and can ask for many.
            if !repetition::may_insert(&field) {
                break;
            }
            out.push_str(&field);
            rest = chars.as_str();
        }
        out.push_str(rest);
        out
    }

    /// What a letter stands for: nothing if it is unknown.
    fn field(&self, letter: char, modifiers: Modifiers) -> String {
        let number = |number, digits| modifiers.number(number, digits, '0');
        let spaced = |number| modifiers.number(number, 2, ' ');
        let text = |text: &str| modifiers.text(text);
        let combined = |format| modifiers.text(&self.format(format));
        let weekday = WEEKDAYS[self.weekday as usize];
        let month = MONTHS[self.month - 1];
        let hour = self.seconds / 3600;
        let short_hour = (hour + 11) % 12 + 1;
        let half = if hour < 12 { "am" } else { "pm" };
        let (week_year, week) = self.iso_week();
        match letter {
            '%' => text("%"),
            'n' => text("\n"),
            't' => text("\t"),
            'a' => text(&weekday[..3]),
            'A' => text(weekday),
            'b' | 'h' => text(&month[..3]),
            'B' => text(month),
            'p' => text(&half.to_uppercase()),
            'P' => text(half),
            'Z' => text("UTC"),
            'c' => combined("%a %b %e %H:%M:%S UTC %Y"),
            'D' | 'x' => combined("%m/%d/%y"),
            'F' => combined("%Y-%m-%d"),
            'R' => combined("%H:%M"),
            'T' | 'X' => combined("%H:%M:%S"),
            'r' => combined("%I:%M:%S %p"),
            'd' => number(self.day, 2),
            'e' => spaced(self.day),
            'm' => number(self.month as i64, 2),
            'y' => number(self.year % 100, 2),
            'Y' => number(self.year, 0),
            'C' => number(self.year / 100, 0),
            'j' => number(self.day_of_year, 3),
            'U' => number((self.day_of_year + 6 - (self.weekday + 1) % 7) / 7, 2),
            'W' => number((self.day_of_year + 6 - self.weekday) / 7, 2),
            'V' => number(week, 2),
            'G' => number(week_year, 0),
            'g' => number(week_year % 100, 2),
            'f' => number(week_year / 100, 0),
            'u' => number(self.weekday + 1, 1),
            'w' => number((self.weekday + 1) % 7, 1),
            'H' => number(hour, 2),
            'k' => spaced(hour),
            'I' => number(short_hour, 2),
            'l' => spaced(short_hour),
            'M' => number(self.seconds / 60 % 60, 2),
            'S' => number(self.seconds % 60, 2),
            's' => number(self.time.as_secs() as i64, 1),
            'q' => modifiers.fraction(self.time.subsec_nanos(), ""),
            'Q' => modifiers.fraction(self.time.subsec_nanos(), "."),
            'z' => modifiers.offset(),
            _ => String::new(),
        }
    }

    /// The year and the number of the week, which belongs to the year that has
    /// its Thursday.
    fn iso_week(&self) -> (i64, i64) {
        let thursday = self.day_of_year + 3 - self.weekday;
        let days_in = |year: i64| {
            let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            if is_leap { 366 } else { 365 }
        };
        let (year, thursday) = if thursday < 1 {
            (self.year - 1, thursday + days_in(self.year - 1))
        } else if thursday > days_in(self.year) {
            (self.year + 1, thursday - days_in(self.year))
        } else {
            (self.year, thursday)
        };
        (year, (thursday - 1) / 7 + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64, format: &str) -> String {
        Moment::new(Duration::from_secs(seconds)).format(format)
    }

    #[test]
    fn letters_flags_and_widths_match_the_reference() {
        let time = 1_044_334_807;
        assert_eq!(
            at(time, "%F %T %a %B %e %-d %j"),
            "2003-02-04 05:00:07 Tue February  4 4 035"
        );
        assert_eq!(
            at(time, "%^a %#Z %5Y %05b %-I %P"),
            "TUE utc 02003 00Feb 5 am"
        );
        assert_eq!(at(time, "%Ez %z %Q|%q"), "+00:00 +0000 |000000000000");
        assert_eq!(at(time, "100% |%i%% %"), "100|% %");
        assert_eq!(at(time, "%% %-"), "% %-");
        assert_eq!(at(time, "%999999999999999999999d").len(), MAX_WIDTH);
    }

    #[test]
    fn weeks_at_the_turn_of_the_year_belong_to_their_thursday() {
        assert_eq!(
            at(1_104_537_600, "%F %G-%V %U %W"),
            "2005-01-01 2004-53 00 00"
        );
        assert_eq!(
            at(1_735_603_200, "%F %G-%V %U %W"),
            "2024-12-31 2025-01 52 53"
        );
    }
}
