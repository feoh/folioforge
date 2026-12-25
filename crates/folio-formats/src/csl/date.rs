//! CSL JSON dates, rendered as the EDTF-style strings Pandoc 3.14 stores in
//! reference metadata.
//!
//! A date is either a `date-parts` object (optionally `circa` or `literal`),
//! a `raw` string, or a bare string. Raw strings are tried as EDTF first, then
//! with the reference's older month/day/year heuristics, and are otherwise
//! kept verbatim as a literal.

use super::json::Json;
use folio_core::model::{Document, MetaValue};
use std::collections::BTreeMap;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct CslDate {
    pub(crate) parts: Vec<Vec<i64>>,
    pub(crate) circa: bool,
    pub(crate) literal: Option<String>,
}

/// Write the dates that a bibliography reader kept as text the way Pandoc
/// shows them in metadata, where they look like any other date.
pub(crate) fn flatten_literals(document: &mut Document) {
    let Some(MetaValue::List(references)) = document.metadata.get_mut("references") else {
        return;
    };
    for reference in references {
        let MetaValue::Map(fields) = reference else {
            continue;
        };
        for value in fields.values_mut() {
            // Only dates are mappings in a reference.
            if let MetaValue::Map(date) = value
                && let Some(MetaValue::String(literal)) = date.get("literal")
            {
                let mark = if date.contains_key("circa") { "~" } else { "" };
                *value = MetaValue::String(format!("{literal}{mark}"));
            }
        }
    }
}

impl CslDate {
    /// The date as metadata, with a date given as text told apart from others.
    pub(crate) fn metadata(&self) -> MetaValue {
        let Some(literal) = &self.literal else {
            return MetaValue::String(self.render());
        };
        let mut fields =
            BTreeMap::from([("literal".to_owned(), MetaValue::String(literal.clone()))]);
        if self.circa {
            fields.insert("circa".to_owned(), MetaValue::Bool(true));
        }
        MetaValue::Map(fields)
    }

    /// The metadata string Pandoc writes for this date.
    pub(crate) fn render(&self) -> String {
        let mut rendered = match &self.literal {
            Some(literal) => literal.clone(),
            None => self
                .parts
                .iter()
                .map(|parts| render_parts(parts))
                .collect::<Vec<_>>()
                .join("/"),
        };
        if self.circa {
            rendered.push('~');
        }
        rendered
    }
}

fn render_parts(parts: &[i64]) -> String {
    let Some(&year) = parts.first() else {
        return String::new();
    };
    if parts.len() == 1 && year == 0 {
        return String::new();
    }
    let mut rendered = String::new();
    if !(-10_000..=9_999).contains(&year) {
        rendered.push('y');
    }
    if year < -1 {
        rendered.push_str(&format!("{:05}", year + 1));
    } else {
        rendered.push_str(&format!("{year:04}"));
    }
    for part in parts.iter().skip(1).take(2) {
        rendered.push_str(&format!("-{part:02}"));
    }
    rendered
}

/// Parse a CSL JSON date value; `path` locates errors in the reference style.
pub(super) fn parse(value: &Json, path: &str) -> Result<CslDate, String> {
    match value {
        Json::String(raw) => Ok(parse_raw(raw)),
        object @ Json::Object(_) => {
            if let Some(Json::String(raw)) = object.get("raw") {
                return Ok(parse_raw(raw));
            }
            let parts = match object.get("date-parts") {
                None => Vec::new(),
                Some(Json::Array(ranges)) => ranges
                    .iter()
                    .map(|range| parse_parts(range, path))
                    .collect::<Result<_, _>>()?,
                Some(other) => {
                    return Err(format!(
                        "Error in {path}['date-parts']: parsing [] failed, expected Array, but encountered {}",
                        other.type_name()
                    ));
                }
            };
            let circa = object.get("circa").is_some_and(as_bool_lenient);
            let literal = match object.get("literal") {
                None | Some(Json::Null) => None,
                Some(Json::String(literal)) => Some(literal.clone()),
                Some(other) => {
                    return Err(format!(
                        "Error in {path}.literal: parsing Text failed, expected String, but encountered {}",
                        other.type_name()
                    ));
                }
            };
            Ok(CslDate {
                parts,
                circa,
                literal,
            })
        }
        other => Err(format!(
            "Error in {path}: parsing Date failed, expected Object, but encountered {}",
            other.type_name()
        )),
    }
}

/// `circa` accepts `true`, `"true"` and `1`; any other value means false.
fn as_bool_lenient(value: &Json) -> bool {
    match value {
        Json::Bool(value) => *value,
        Json::String(text) => text == "true",
        Json::Number(number) => number.integral() == Some(1),
        _ => false,
    }
}

fn parse_parts(range: &Json, path: &str) -> Result<Vec<i64>, String> {
    let location = format!("{path}['date-parts'][0]");
    let Json::Array(parts) = range else {
        return Err(format!(
            "Error in {location}: parsing [] failed, expected Array, but encountered {}",
            range.type_name()
        ));
    };
    let mut numbers = Vec::new();
    for part in parts {
        match part {
            Json::String(text) if text.is_empty() => {}
            Json::String(text) => numbers.push(
                signed_decimal(text).ok_or_else(|| format!("Error in {location}: not a number"))?,
            ),
            Json::Number(number) => numbers.push(number.integral().ok_or_else(|| {
                format!(
                    "Error in {location}: parsing Int failed, value is either floating or will cause over or underflow {number}"
                )
            })?),
            other => {
                return Err(format!(
                    "Error in {location}: expected Number, but encountered {}",
                    other.type_name()
                ));
            }
        }
    }
    Ok(numbers)
}

fn signed_decimal(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn unsigned_decimal(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Parse a raw date string: EDTF, then the older heuristics, else a literal.
pub(super) fn parse_raw(raw: &str) -> CslDate {
    edtf(raw).or_else(|| old_style(raw)).unwrap_or(CslDate {
        literal: Some(raw.to_owned()),
        ..CslDate::default()
    })
}

/// EDTF subset: `/`-separated dates, each `YYYY[-MM[-DD]]` (or `y`-prefixed
/// long years) with an optional time, uncertainty markers, or empty (open).
/// Years are shifted so EDTF year 0 is 1 BC, CSL year -1.
/// Unspecified digits, written `u`, make a single date a range.
/// The BibTeX reader uses this parser directly, without the fallbacks.
pub(crate) fn edtf(raw: &str) -> Option<CslDate> {
    if raw.contains('u') {
        if raw.contains('/') {
            return None;
        }
        let mut date = edtf(&raw.replace('u', "0"))?;
        date.parts.extend(edtf(&raw.replace('u', "9"))?.parts);
        return Some(date);
    }
    let mut parts = Vec::new();
    let mut circa = false;
    for piece in raw.split('/') {
        let piece = piece.trim();
        circa |= piece.ends_with('~');
        let piece = piece
            .split(['?', '~', '%'])
            .next()
            .unwrap_or_default()
            .split('T')
            .next()
            .unwrap_or_default();
        parts.push(edtf_date(piece)?);
    }
    Some(CslDate {
        parts,
        circa,
        literal: None,
    })
}

fn edtf_date(text: &str) -> Option<Vec<i64>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    let (year, rest) = if let Some(long) = text.strip_prefix('y') {
        let (negative, digits) = match long.strip_prefix('-') {
            Some(digits) => (true, digits),
            None => (false, long),
        };
        let length = digits.bytes().take_while(u8::is_ascii_digit).count();
        if length < 4 {
            return None;
        }
        let magnitude: i64 = digits[..length].parse().ok()?;
        (
            if negative { -magnitude } else { magnitude },
            &digits[length..],
        )
    } else {
        let (negative, digits) = match text.strip_prefix('-') {
            Some(digits) => (true, digits),
            None => (false, text),
        };
        let year = digits
            .get(..4)
            .filter(|year| year.bytes().all(|byte| byte.is_ascii_digit()))?;
        let magnitude: i64 = year.parse().ok()?;
        (if negative { -magnitude } else { magnitude }, &digits[4..])
    };
    let year = if year <= 0 { year - 1 } else { year };
    let mut parts = vec![year];
    let mut rest = rest;
    while !rest.is_empty() {
        if parts.len() == 3 {
            return None;
        }
        let two = rest.strip_prefix('-')?.get(..2)?;
        if !two.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        parts.push(two.parse().ok()?);
        rest = &rest[3..];
    }
    Some(parts)
}

/// The reference's pre-EDTF heuristics: `-` separates range members; each
/// member is `year`, `month year` or `month day year`, with tokens split on
/// spaces, commas and slashes, and months given as numbers, English month
/// names, or seasons (stored as months 13–16).
fn old_style(raw: &str) -> Option<CslDate> {
    let parts = raw
        .split('-')
        .map(|member| {
            let tokens: Vec<&str> = member.trim().split([' ', ',', '/']).collect();
            if tokens.iter().any(|token| token.is_empty()) {
                return None;
            }
            match tokens.as_slice() {
                [year] => Some(vec![unsigned_decimal(year)?]),
                [month, year] => Some(vec![unsigned_decimal(year)?, month_number(month)?]),
                [month, day, year] => Some(vec![
                    unsigned_decimal(year)?,
                    month_number(month)?,
                    unsigned_decimal(day)?,
                ]),
                _ => None,
            }
        })
        .collect::<Option<Vec<_>>>()?;
    Some(CslDate {
        parts,
        circa: false,
        literal: None,
    })
}

fn month_number(token: &str) -> Option<i64> {
    if let Some(number) = unsigned_decimal(token) {
        return Some(number);
    }
    let lower = token.to_lowercase();
    let prefix: String = lower.chars().take(3).collect();
    if prefix.chars().count() < 3 {
        return None;
    }
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    const SEASONS: [&str; 4] = ["spr", "sum", "fal", "win"];
    MONTHS
        .iter()
        .position(|month| *month == prefix)
        .map(|index| index as i64 + 1)
        .or_else(|| {
            SEASONS
                .iter()
                .position(|season| *season == prefix)
                .map(|index| index as i64 + 13)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(text: &str) -> String {
        parse_raw(text).render()
    }

    #[test]
    fn edtf_dates_shift_years_and_keep_uncertainty_markers() {
        assert_eq!(raw("2020-03-04/2021"), "2020-03-04/2021");
        assert_eq!(raw("0000"), "-001");
        assert_eq!(raw("-0049"), "-0049");
        assert_eq!(raw("y-10000"), "y-10000");
        assert_eq!(raw("y12345"), "y12345");
        assert_eq!(raw("2020~/2021"), "2020/2021~");
        assert_eq!(raw("2020~?"), "2020");
        assert_eq!(raw("1999-05-06T12:00:00Z"), "1999-05-06");
        assert_eq!(raw("?2020"), "");
        assert_eq!(raw("  2020 "), "2020");
    }

    #[test]
    fn old_style_heuristics_match_the_reference() {
        assert_eq!(raw("2020-3-4"), "2020/0003/0004");
        assert_eq!(raw("March 2020"), "2020-03");
        assert_eq!(raw("5/4/2020"), "2020-05-04");
        assert_eq!(raw("2020 3 4"), "0004-2020-03");
        assert_eq!(raw("Spring 2020 - Summer 2021"), "2020-13/2021-14");
        assert_eq!(raw("20201"), "y20201");
        assert_eq!(raw("2020-0"), "2020/");
        assert_eq!(raw("2020-03/04"), "2020/0004-03");
    }

    #[test]
    fn unparseable_raw_dates_stay_literal() {
        for text in [
            "March 4, 2020",
            "c. 2020",
            "-1",
            "  5 /  2020 ",
            "2020 ~",
            "..",
            "y123",
        ] {
            assert_eq!(raw(text), text);
        }
    }
}
