//! JSON values with the semantics the reference notebook decoder relies on.
//!
//! Numbers keep their exact decimal digits (the reference prints them from an
//! arbitrary-precision decimal, not a double), objects are key-sorted maps in
//! which the first occurrence of a duplicate key wins, and [`encode`] writes
//! compact JSON with the reference encoder's escaping rules.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Nesting deeper than this is rejected instead of risking the stack.
const MAX_DEPTH: usize = 512;
/// Integer renderings longer than this many digits are rejected.
const MAX_INTEGER_DIGITS: i64 = 100_000;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum JsonValue {
    Null,
    Bool(bool),
    Number(JsonNumber),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub(super) fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }
}

impl From<&str> for JsonValue {
    fn from(text: &str) -> Self {
        Self::String(text.to_owned())
    }
}

/// A decimal number `±coefficient × 10^exponent` exactly as written.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct JsonNumber {
    negative: bool,
    /// Decimal digits without leading zeros; `"0"` for zero.
    coefficient: String,
    exponent: i64,
}

impl From<i64> for JsonValue {
    fn from(value: i64) -> Self {
        Self::Number(JsonNumber {
            negative: value < 0,
            coefficient: value.unsigned_abs().to_string(),
            exponent: 0,
        })
    }
}

impl JsonNumber {
    fn is_zero(&self) -> bool {
        self.coefficient == "0"
    }

    /// Significant digits without trailing zeros and the matching exponent.
    fn normalized(&self) -> (&str, i64) {
        let digits = self.coefficient.trim_end_matches('0');
        let removed = (self.coefficient.len() - digits.len()) as i64;
        (digits, self.exponent.saturating_add(removed))
    }

    fn sign(&self) -> &'static str {
        if self.negative && !self.is_zero() {
            "-"
        } else {
            ""
        }
    }

    fn is_integer(&self) -> bool {
        self.is_zero() || self.normalized().1 >= 0
    }

    /// The value as a machine integer, when it is integral and in range.
    pub(super) fn to_i64(&self) -> Option<i64> {
        if self.is_zero() {
            return Some(0);
        }
        let (digits, exponent) = self.normalized();
        if exponent < 0 || digits.len() as i64 + exponent > 19 {
            return None;
        }
        let mut value: i128 = digits.parse().ok()?;
        for _ in 0..exponent {
            value = value.checked_mul(10)?;
        }
        if self.negative {
            value = -value;
        }
        i64::try_from(value).ok()
    }

    /// Integer digits of `coefficient × 10^exponent` for `exponent >= 0`.
    fn integer_text(&self, digits: &str, exponent: i64) -> Result<String, String> {
        if digits.len() as i64 + exponent > MAX_INTEGER_DIGITS {
            return Err("number is too large to render".into());
        }
        let mut text = String::from(self.sign());
        text.push_str(digits);
        text.extend(std::iter::repeat_n('0', exponent as usize));
        Ok(text)
    }

    /// The reference's metadata rendering: integral values as integers,
    /// everything else in decimal `show` form.
    pub(super) fn meta_text(&self) -> Result<String, String> {
        if self.is_zero() {
            return Ok("0".into());
        }
        if self.is_integer() {
            let (digits, exponent) = self.normalized();
            return self.integer_text(digits, exponent);
        }
        Ok(self.show())
    }

    /// The reference encoder's rendering, which expands non-negative written
    /// exponents up to 1024 and otherwise falls back to `show`.
    fn encoded_text(&self) -> Result<String, String> {
        if (0..=1024).contains(&self.exponent) {
            if self.is_zero() {
                return Ok("0".into());
            }
            return self.integer_text(&self.coefficient, self.exponent);
        }
        Ok(self.show())
    }

    /// Generic decimal `show`: fixed notation for magnitudes in `[0.1, 10^7)`,
    /// exponent notation otherwise.
    fn show(&self) -> String {
        if self.is_zero() {
            return "0.0".into();
        }
        let (digits, exponent) = self.normalized();
        // The value is 0.digits × 10^point.
        let point = digits.len() as i64 + exponent;
        let mut text = String::from(self.sign());
        if !(0..=7).contains(&point) {
            let (first, rest) = digits.split_at(1);
            text.push_str(first);
            text.push('.');
            text.push_str(if rest.is_empty() { "0" } else { rest });
            let _ = write!(text, "e{}", point - 1);
        } else if point == 0 {
            text.push_str("0.");
            text.push_str(digits);
        } else {
            let point = point as usize;
            if digits.len() <= point {
                text.push_str(digits);
                text.extend(std::iter::repeat_n('0', point - digits.len()));
                text.push_str(".0");
            } else {
                text.push_str(&digits[..point]);
                text.push('.');
                text.push_str(&digits[point..]);
            }
        }
        text
    }
}

pub(super) fn parse(source: &str) -> Result<JsonValue, String> {
    let mut parser = Parser {
        bytes: source.as_bytes(),
        source,
        position: 0,
    };
    parser.skip_whitespace();
    let value = parser.value(0)?;
    parser.skip_whitespace();
    if parser.position < parser.bytes.len() {
        return Err(parser.error("trailing characters after the JSON value"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    source: &'a str,
    position: usize,
}

impl Parser<'_> {
    fn error(&self, message: &str) -> String {
        if self.position >= self.bytes.len() {
            format!("unexpected end of input: {message}")
        } else {
            format!("{message} at byte {}", self.position)
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    fn expect_literal(&mut self, literal: &str, value: JsonValue) -> Result<JsonValue, String> {
        if self.bytes[self.position..].starts_with(literal.as_bytes()) {
            self.position += literal.len();
            Ok(value)
        } else {
            Err(self.error("invalid literal"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<JsonValue, String> {
        match self.peek() {
            None => Err(self.error("expecting a JSON value")),
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => self.string().map(JsonValue::String),
            Some(b't') => self.expect_literal("true", JsonValue::Bool(true)),
            Some(b'f') => self.expect_literal("false", JsonValue::Bool(false)),
            Some(b'n') => self.expect_literal("null", JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.number().map(JsonValue::Number),
            Some(_) => Err(self.error("expecting a JSON value")),
        }
    }

    fn check_depth(&self, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            Err(format!("JSON nesting exceeds {MAX_DEPTH} levels"))
        } else {
            Ok(())
        }
    }

    fn object(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.check_depth(depth)?;
        self.position += 1;
        let mut members = BTreeMap::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(JsonValue::Object(members));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expecting an object key"));
            }
            let key = self.string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.error("expecting ':'"));
            }
            self.position += 1;
            self.skip_whitespace();
            let value = self.value(depth)?;
            members.entry(key).or_insert(value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.position += 1,
                Some(b'}') => {
                    self.position += 1;
                    return Ok(JsonValue::Object(members));
                }
                _ => return Err(self.error("expecting ',' or '}'")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.check_depth(depth)?;
        self.position += 1;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.value(depth)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.position += 1,
                Some(b']') => {
                    self.position += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(self.error("expecting ',' or ']'")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .source
            .get(self.position..self.position + 4)
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or_else(|| self.error("invalid \\u escape"))?;
        self.position += 4;
        Ok(u32::from_str_radix(digits, 16).expect("four hex digits"))
    }

    fn string(&mut self) -> Result<String, String> {
        self.position += 1;
        let mut text = String::new();
        loop {
            let start = self.position;
            while let Some(byte) = self.peek() {
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                self.position += 1;
            }
            text.push_str(&self.source[start..self.position]);
            match self.peek() {
                None => return Err(self.error("unterminated string")),
                Some(b'"') => {
                    self.position += 1;
                    return Ok(text);
                }
                Some(b'\\') => {
                    self.position += 1;
                    let escape = self
                        .peek()
                        .ok_or_else(|| self.error("unterminated escape"))?;
                    self.position += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{8}'),
                        b'f' => text.push('\u{c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&unit) {
                                if !self.bytes[self.position..].starts_with(b"\\u") {
                                    return Err(self.error("unpaired surrogate escape"));
                                }
                                self.position += 2;
                                let low = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&low) {
                                    return Err(self.error("unpaired surrogate escape"));
                                }
                                0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00)
                            } else {
                                unit
                            };
                            text.push(
                                char::from_u32(code)
                                    .ok_or_else(|| self.error("unpaired surrogate escape"))?,
                            );
                        }
                        _ => return Err(self.error("invalid escape")),
                    }
                }
                Some(_) => return Err(self.error("unescaped control character in string")),
            }
        }
    }

    fn digits(&mut self) -> &str {
        let start = self.position;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
        &self.source[start..self.position]
    }

    fn number(&mut self) -> Result<JsonNumber, String> {
        let negative = self.peek() == Some(b'-');
        if negative {
            self.position += 1;
        }
        let integer = self.digits().to_owned();
        if integer.is_empty() || (integer.len() > 1 && integer.starts_with('0')) {
            return Err(self.error("invalid number"));
        }
        let mut fraction = String::new();
        if self.peek() == Some(b'.') {
            self.position += 1;
            fraction = self.digits().to_owned();
            if fraction.is_empty() {
                return Err(self.error("invalid number"));
            }
        }
        let mut written_exponent: i64 = 0;
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.position += 1;
            let exponent_negative = match self.peek() {
                Some(b'-') => {
                    self.position += 1;
                    true
                }
                Some(b'+') => {
                    self.position += 1;
                    false
                }
                _ => false,
            };
            let digits = self.digits();
            if digits.is_empty() {
                return Err(self.error("invalid number"));
            }
            written_exponent = digits
                .parse::<i64>()
                .ok()
                .filter(|exponent| *exponent < i64::MAX / 4)
                .ok_or_else(|| self.error("number exponent out of range"))?;
            if exponent_negative {
                written_exponent = -written_exponent;
            }
        }
        let mut coefficient = format!("{integer}{fraction}");
        let significant = coefficient.trim_start_matches('0').len();
        coefficient.drain(..coefficient.len() - significant);
        if coefficient.is_empty() {
            coefficient.push('0');
        }
        Ok(JsonNumber {
            negative,
            coefficient,
            exponent: written_exponent - fraction.len() as i64,
        })
    }
}

/// Compact JSON in the reference encoder's style: sorted keys, raw non-ASCII,
/// and `\u00XX` only for control characters without a short escape.
pub(super) fn encode(value: &JsonValue) -> Result<String, String> {
    let mut output = String::new();
    encode_into(value, &mut output)?;
    Ok(output)
}

fn encode_into(value: &JsonValue, output: &mut String) -> Result<(), String> {
    match value {
        JsonValue::Null => output.push_str("null"),
        JsonValue::Bool(true) => output.push_str("true"),
        JsonValue::Bool(false) => output.push_str("false"),
        JsonValue::Number(number) => output.push_str(&number.encoded_text()?),
        JsonValue::String(text) => encode_string(text, output),
        JsonValue::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                encode_into(item, output)?;
            }
            output.push(']');
        }
        JsonValue::Object(members) => {
            output.push('{');
            for (index, (key, item)) in members.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                encode_string(key, output);
                output.push(':');
                encode_into(item, output)?;
            }
            output.push('}');
        }
    }
    Ok(())
}

/// Keys that come first in an object, in this order; the rest are sorted.
const LEADING_KEYS: [&str; 12] = [
    "cells",
    "nbformat",
    "nbformat_minor",
    "cell_type",
    "output_type",
    "execution_count",
    "metadata",
    "outputs",
    "source",
    "data",
    "name",
    "text",
];

/// JSON indented by one space per level in the reference notebook key order.
pub(super) fn encode_pretty(value: &JsonValue) -> Result<String, String> {
    let mut output = String::new();
    pretty_into(value, 1, &mut output)?;
    output.push('\n');
    Ok(output)
}

fn pretty_into(value: &JsonValue, indent: usize, output: &mut String) -> Result<(), String> {
    let line = |output: &mut String, index: usize, indent: usize| {
        output.push_str(if index > 0 { ",\n" } else { "\n" });
        output.extend(std::iter::repeat_n(' ', indent));
    };
    match value {
        JsonValue::Array(items) if !items.is_empty() => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                line(output, index, indent);
                pretty_into(item, indent + 1, output)?;
            }
            line(output, 0, indent - 1);
            output.push(']');
        }
        JsonValue::Object(members) if !members.is_empty() => {
            let mut members = members.iter().collect::<Vec<_>>();
            members.sort_by_key(|(key, _)| {
                LEADING_KEYS
                    .iter()
                    .position(|leading| leading == key)
                    .unwrap_or(LEADING_KEYS.len())
            });
            output.push('{');
            for (index, (key, item)) in members.into_iter().enumerate() {
                line(output, index, indent);
                encode_string(key, output);
                output.push_str(": ");
                pretty_into(item, indent + 1, output)?;
            }
            line(output, 0, indent - 1);
            output.push('}');
        }
        _ => encode_into(value, output)?,
    }
    Ok(())
}

fn encode_string(text: &str, output: &mut String) {
    output.push('"');
    for c in text.chars() {
        match c {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(output, "\\u{:04x}", c as u32);
            }
            c => output.push(c),
        }
    }
    output.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(text: &str) -> JsonNumber {
        match parse(text).unwrap() {
            JsonValue::Number(number) => number,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn numbers_render_like_the_reference_metadata() {
        for (input, expected) in [
            ("1", "1"),
            ("1.0", "1"),
            ("1e10", "10000000000"),
            ("1e-5", "1.0e-5"),
            ("-0", "0"),
            ("-0.0", "0"),
            ("0.1", "0.1"),
            ("1E2", "100"),
            ("0.000123", "1.23e-4"),
            ("123456.789", "123456.789"),
            ("12345678.5", "1.23456785e7"),
            ("9999999.9", "9999999.9"),
            ("0.05", "5.0e-2"),
            ("-2.5", "-2.5"),
            ("0.1234567890123456789", "0.1234567890123456789"),
        ] {
            assert_eq!(number(input).meta_text().unwrap(), expected, "{input}");
        }
    }

    #[test]
    fn numbers_encode_like_the_reference_encoder() {
        for (input, expected) in [
            ("1.0", "1.0"),
            ("1e10", "10000000000"),
            ("1e-5", "1.0e-5"),
            ("2.50", "2.5"),
            ("1.0e0", "1.0"),
            ("1.25E+3", "1250"),
            ("0.0", "0.0"),
            ("-0.0", "0.0"),
            ("-0", "0"),
            ("1e1025", "1.0e1025"),
            ("7e-1", "0.7"),
            ("10000000", "10000000"),
        ] {
            assert_eq!(number(input).encoded_text().unwrap(), expected, "{input}");
        }
    }

    #[test]
    fn integers_accept_integral_decimals_in_range() {
        assert_eq!(number("4.0").to_i64(), Some(4));
        assert_eq!(number("1e3").to_i64(), Some(1000));
        assert_eq!(number("-3").to_i64(), Some(-3));
        assert_eq!(number("5.5").to_i64(), None);
        assert_eq!(number("99999999999999999999").to_i64(), None);
        assert_eq!(number("1e999999").to_i64(), None);
    }

    #[test]
    fn duplicate_keys_keep_the_first_value_and_sort() {
        let value = parse(r#"{"b":1,"a":2,"b":3}"#).unwrap();
        assert_eq!(encode(&value).unwrap(), r#"{"a":2,"b":1}"#);
    }

    #[test]
    fn strings_escape_only_what_the_reference_escapes() {
        let value =
            parse(r#"["<&>\u00e9\u2028\t/\u0001\"\\\u007f\ud83d\ude00\u000b\b\f\r\n"]"#).unwrap();
        assert_eq!(
            encode(&value).unwrap(),
            "[\"<&>é\u{2028}\\t/\\u0001\\\"\\\\\u{7f}😀\\u000b\\u0008\\u000c\\r\\n\"]"
        );
    }

    #[test]
    fn malformed_input_is_rejected_without_panicking() {
        for input in [
            "",
            "{",
            "[1,",
            "{\"a\" 1}",
            "\"\\ud800\"",
            "\"\\q\"",
            "\"a\nb\"",
            "01",
            "1.",
            "-",
            "{} x",
            "1e99999999999999999999",
        ] {
            assert!(parse(input).is_err(), "{input:?}");
        }
        let deep = format!("{}{}", "[".repeat(600), "]".repeat(600));
        assert!(parse(&deep).is_err());
        let shallow = format!("{}{}", "[".repeat(500), "]".repeat(500));
        assert!(parse(&shallow).is_ok());
    }
}
