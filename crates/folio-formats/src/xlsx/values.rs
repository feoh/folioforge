//! Numbers and dates as Pandoc prints them.

/// Seconds in a day.
const DAY: i128 = 86_400;
/// Significant digits that a printed number keeps.
const PRECISION: usize = 15;

/// Parts of a date and time that a number format shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DateFormat {
    Date,
    Time { seconds: bool },
    DateTime { seconds: bool },
}

impl DateFormat {
    /// Meaning of the number formats that a workbook need not define.
    pub(super) fn builtin(id: u32) -> Option<Self> {
        match id {
            14..=17 => Some(Self::Date),
            18 | 20 => Some(Self::Time { seconds: false }),
            19 | 21 | 45 | 47 => Some(Self::Time { seconds: true }),
            22 => Some(Self::DateTime { seconds: false }),
            _ => None,
        }
    }

    /// Classify a format code by the date letters in its first section.
    /// Elapsed times such as `[h]:mm` are not dates.
    pub(super) fn from_code(code: &str) -> Option<Self> {
        let mut letters = String::new();
        let mut characters = code.chars();
        while let Some(character) = characters.next() {
            match character {
                ';' => break,
                '"' => {
                    characters.by_ref().find(|next| *next == '"');
                }
                '\\' | '_' | '*' => {
                    characters.next();
                }
                '[' => {
                    let content: String = characters.by_ref().take_while(|c| *c != ']').collect();
                    if !content.is_empty() && content.chars().all(|c| "hmsHMS".contains(c)) {
                        return None;
                    }
                }
                _ => letters.push(character.to_ascii_lowercase()),
            }
        }
        let seconds = letters.contains('s');
        let time = seconds || letters.contains('h');
        let date = letters.contains(['y', 'd']) || (letters.contains('m') && !time);
        match (date, time) {
            (true, true) => Some(Self::DateTime { seconds }),
            (true, false) => Some(Self::Date),
            (false, true) => Some(Self::Time { seconds }),
            (false, false) => None,
        }
    }

    /// Print a serial number, or `None` if the calendar has no such day.
    pub(super) fn print(self, serial: f64, date_1904: bool) -> Option<String> {
        if !serial.is_finite() || !(0.0..1e30).contains(&serial) {
            return None;
        }
        let total = (serial * DAY as f64).round_ties_even() as i128;
        let (day, second) = (total / DAY, total % DAY);
        let time = |seconds: bool| {
            let (hour, minute) = (second / 3600, second % 3600 / 60);
            if seconds {
                format!("{hour:02}:{minute:02}:{:02}", second % 60)
            } else {
                format!("{hour:02}:{minute:02}")
            }
        };
        match self {
            Self::Time { seconds } => Some(time(seconds)),
            Self::Date => calendar_date(day, date_1904),
            Self::DateTime { seconds } => Some(format!(
                "{} {}",
                calendar_date(day, date_1904)?,
                time(seconds)
            )),
        }
    }
}

/// ISO date of a day number. The 1900 system has no day zero, and its day 60
/// is a 29 February that did not exist.
fn calendar_date(day: i128, date_1904: bool) -> Option<String> {
    let shifted = match day {
        _ if date_1904 => day + 695_361,
        0 | 60 => return None,
        1..=59 => day + 693_900,
        _ => day + 693_899,
    };
    // Civil date from a day count that starts on 1 March of year 0.
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Read a number in the notation of a Haskell literal, which is what decides
/// whether Pandoc treats a cell as a number.
pub(super) fn parse_number(text: &str) -> Option<f64> {
    let mut text = text.trim();
    while let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        text = inner.trim();
    }
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, text),
    };
    let number = unsigned_number(digits)?;
    Some(if negative { -number } else { number })
}

fn unsigned_number(text: &str) -> Option<f64> {
    match text {
        "NaN" => return Some(f64::NAN),
        "Infinity" => return Some(f64::INFINITY),
        _ => {}
    }
    for (prefixes, radix) in [(["0x", "0X"], 16), (["0o", "0O"], 8)] {
        if let Some(digits) = prefixes.iter().find_map(|prefix| text.strip_prefix(prefix)) {
            return digits
                .chars()
                .try_fold(None, |value: Option<f64>, character| {
                    let digit = character.to_digit(radix)?;
                    Some(Some(
                        value.unwrap_or(0.0) * f64::from(radix) + f64::from(digit),
                    ))
                })?;
        }
    }
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (text, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let valid = digits(whole)
        && fraction.is_none_or(digits)
        && exponent
            .is_none_or(|exponent| digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent)));
    valid.then(|| text.parse().ok()).flatten()
}

/// Print a number with fifteen significant digits, in scientific notation if
/// it is very large or very small.
pub(super) fn print_number(number: f64) -> String {
    if number.is_nan() {
        return "NaN".into();
    }
    if number.is_infinite() {
        return if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .into();
    }
    if number == 0.0 {
        return "0".into();
    }
    let sign = if number < 0.0 { "-" } else { "" };
    let (digits, exponent) = significant_digits(number.abs());
    let count = digits.len() as i32;
    let body = if !(-9..11).contains(&exponent) {
        let (first, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        let exponent_sign = if exponent < 0 { '-' } else { '+' };
        format!("{first}{point}{rest}E{exponent_sign}{}", exponent.abs())
    } else if exponent < 0 {
        format!("0.{}{digits}", "0".repeat((-exponent - 1) as usize))
    } else if count <= exponent + 1 {
        format!("{digits}{}", "0".repeat((exponent + 1 - count) as usize))
    } else {
        let (whole, fraction) = digits.split_at((exponent + 1) as usize);
        format!("{whole}.{fraction}")
    };
    format!("{sign}{body}")
}

/// Decimal digits of a positive number, rounded half up from its shortest
/// representation, and the exponent of the first one.
fn significant_digits(number: f64) -> (String, i32) {
    let text = format!("{number:e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let mut exponent: i32 = exponent.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    if digits.len() > PRECISION {
        let round_up = digits[PRECISION] >= b'5';
        digits.truncate(PRECISION);
        if round_up {
            while digits.last() == Some(&b'9') {
                digits.pop();
            }
            match digits.last_mut() {
                Some(last) => *last += 1,
                None => {
                    digits.push(b'1');
                    exponent += 1;
                }
            }
        }
    }
    while digits.len() > 1 && digits.last() == Some(&b'0') {
        digits.pop();
    }
    (digits.into_iter().map(char::from).collect(), exponent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_with_fifteen_digits() {
        for (source, printed) in [
            ("1.0", "1"),
            ("0.30000000000000004", "0.3"),
            ("100000000000", "1E+11"),
            ("123456789012345678", "1.23456789012346E+17"),
            ("999999999999999.9", "1E+15"),
            ("1e-9", "0.000000001"),
            ("2.5E-10", "2.5E-10"),
            ("(- 0x10)", "-16"),
            ("1e400", "Infinity"),
        ] {
            let number = parse_number(source).map(print_number);
            assert_eq!(number.as_deref(), Some(printed), "{source}");
        }
        for text in ["", "+5", ".5", "5.", "1e", "0x", "1_0", "--5", "-(5)"] {
            assert_eq!(parse_number(text), None, "{text}");
        }
    }

    #[test]
    fn date_letters_count_only_in_the_first_section_outside_literals() {
        let time = |seconds| Some(DateFormat::Time { seconds });
        for (code, format) in [
            ("yyyy-mm-dd", Some(DateFormat::Date)),
            ("mm:ss.0", time(true)),
            ("h \"day\"", time(false)),
            ("yyyy hh", Some(DateFormat::DateTime { seconds: false })),
            ("[h]:mm:ss", None),
            ("[Red]0;yyyy", None),
            ("0\\d_y*s", None),
            ("\"unclosed y", None),
        ] {
            assert_eq!(DateFormat::from_code(code), format, "{code}");
        }
    }

    #[test]
    fn dates_skip_the_days_that_the_1900_system_invents() {
        let date = |serial, date_1904| DateFormat::Date.print(serial, date_1904);
        assert_eq!(date(1.0, false).as_deref(), Some("1900-01-01"));
        assert_eq!(date(61.0, false).as_deref(), Some("1900-03-01"));
        assert_eq!(date(45292.5, false).as_deref(), Some("2024-01-01"));
        assert_eq!(date(0.0, true).as_deref(), Some("1904-01-01"));
        assert_eq!(date(0.0, false), None);
        assert_eq!(date(60.5, false), None);
        assert_eq!(date(-1.0, true), None);
        assert_eq!(date(f64::INFINITY, true), None);
    }
}
