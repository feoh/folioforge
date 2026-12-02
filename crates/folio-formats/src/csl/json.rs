//! Minimal JSON parser with the reference's observable semantics for CSL
//! input: the first of duplicate object keys wins, numbers stay exact decimal
//! literals, and errors use the reference's wording where it is stable.

use std::collections::HashSet;

/// Containers nested deeper than this are rejected instead of recursing.
const MAX_DEPTH: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Number(JsonNumber),
    String(String),
    Array(Vec<Json>),
    /// Members in source order; only the first of duplicate keys is kept.
    Object(Vec<(String, Json)>),
}

impl Json {
    pub(super) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The type name the reference uses in error messages.
    pub(super) fn type_name(&self) -> &'static str {
        match self {
            Json::Null => "Null",
            Json::Bool(_) => "Boolean",
            Json::Number(_) => "Number",
            Json::String(_) => "String",
            Json::Array(_) => "Array",
            Json::Object(_) => "Object",
        }
    }
}

/// A JSON number kept as its literal text.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct JsonNumber(String);

impl std::fmt::Display for JsonNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl JsonNumber {
    /// The exact value as a 64-bit integer, if it is integral and in range.
    pub(super) fn integral(&self) -> Option<i64> {
        let (negative, unsigned) = match self.0.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, self.0.as_str()),
        };
        let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
            Some(index) => (&unsigned[..index], Some(&unsigned[index + 1..])),
            None => (unsigned, None),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = format!("{whole}{fraction}");
        let digits = digits.trim_start_matches('0');
        if digits.is_empty() {
            return Some(0);
        }
        let exponent: i64 = exponent.map_or(Ok(0), str::parse).ok()?;
        let scale = exponent.checked_sub(i64::try_from(fraction.len()).ok()?)?;
        let digits = if scale < 0 {
            let removed = usize::try_from(scale.unsigned_abs()).ok()?;
            let kept = digits.len().checked_sub(removed)?;
            if !digits[kept..].bytes().all(|byte| byte == b'0') {
                return None;
            }
            digits[..kept].to_owned()
        } else {
            let zeros = usize::try_from(scale).ok()?;
            if digits.len().saturating_add(zeros) > 19 {
                return None;
            }
            format!("{digits}{}", "0".repeat(zeros))
        };
        let magnitude: i128 = if digits.is_empty() {
            0
        } else {
            digits.parse().ok()?
        };
        i64::try_from(if negative { -magnitude } else { magnitude }).ok()
    }
}

/// Parse one JSON document; surrounding whitespace is allowed.
pub(super) fn parse(text: &str) -> Result<Json, String> {
    let mut parser = Parser {
        text,
        bytes: text.as_bytes(),
        position: 0,
    };
    parser.skip_whitespace();
    let value = parser.value("JSON value", 0)?;
    parser.skip_whitespace();
    if parser.position < parser.bytes.len() {
        return Err("Trailing garbage".into());
    }
    Ok(value)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    position: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    fn unexpected(&self, expecting: &str) -> String {
        if self.position >= self.bytes.len() {
            return format!("Unexpected end-of-input, expecting {expecting}");
        }
        let snippet: String = self.text[self.position..].chars().take(24).collect();
        format!("Unexpected {snippet:?}, expecting {expecting}")
    }

    fn value(&mut self, expecting: &str, depth: usize) -> Result<Json, String> {
        match self.peek() {
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => self.string().map(Json::String),
            Some(b'-' | b'0'..=b'9') => self.number().map(Json::Number),
            Some(_) => {
                for (literal, value) in [
                    ("true", Json::Bool(true)),
                    ("false", Json::Bool(false)),
                    ("null", Json::Null),
                ] {
                    if self.bytes[self.position..].starts_with(literal.as_bytes()) {
                        self.position += literal.len();
                        return Ok(value);
                    }
                }
                Err(self.unexpected(expecting))
            }
            None => Err(self.unexpected(expecting)),
        }
    }

    fn enter(&self, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            Err(format!("JSON nested more than {MAX_DEPTH} levels deep"))
        } else {
            Ok(())
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, String> {
        self.enter(depth)?;
        self.position += 1;
        self.skip_whitespace();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(Json::Array(items));
        }
        let mut expecting = "JSON value or ]";
        loop {
            items.push(self.value(expecting, depth)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.position += 1;
                    self.skip_whitespace();
                    expecting = "JSON value";
                }
                Some(b']') => {
                    self.position += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.unexpected(", or ]")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.enter(depth)?;
        self.position += 1;
        self.skip_whitespace();
        let mut members = Vec::new();
        let mut names = HashSet::new();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(Json::Object(members));
        }
        let mut expecting = "record key literal or }";
        loop {
            if self.peek() != Some(b'"') {
                return Err(self.unexpected(expecting));
            }
            let name = self.string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.unexpected(":"));
            }
            self.position += 1;
            self.skip_whitespace();
            let value = self.value("JSON value", depth)?;
            if names.insert(name.clone()) {
                members.push((name, value));
            }
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.position += 1;
                    self.skip_whitespace();
                    expecting = "key literal";
                }
                Some(b'}') => {
                    self.position += 1;
                    return Ok(Json::Object(members));
                }
                _ => return Err(self.unexpected(", or }")),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        const CONTROL: &str = "Unexpected control character while parsing string literal";
        const ESCAPE: &str = "Cannot decode input: invalid escape sequence in string literal";
        self.position += 1;
        let mut output = String::new();
        loop {
            let start = self.position;
            while let Some(byte) = self.peek() {
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                self.position += 1;
            }
            output.push_str(&self.text[start..self.position]);
            match self.peek() {
                Some(b'"') => {
                    self.position += 1;
                    return Ok(output);
                }
                Some(b'\\') => {
                    self.position += 1;
                    let escaped = self.peek().ok_or(CONTROL)?;
                    self.position += 1;
                    match escaped {
                        b'"' => output.push('"'),
                        b'\\' => output.push('\\'),
                        b'/' => output.push('/'),
                        b'b' => output.push('\u{8}'),
                        b'f' => output.push('\u{c}'),
                        b'n' => output.push('\n'),
                        b'r' => output.push('\r'),
                        b't' => output.push('\t'),
                        b'u' => {
                            let unit = self.hex_unit().ok_or(ESCAPE)?;
                            let code = if (0xD800..0xDC00).contains(&unit) {
                                if !self.bytes[self.position..].starts_with(b"\\u") {
                                    return Err(ESCAPE.into());
                                }
                                self.position += 2;
                                let low = self.hex_unit().ok_or(ESCAPE)?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return Err(ESCAPE.into());
                                }
                                0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00)
                            } else {
                                unit
                            };
                            output.push(char::from_u32(code).ok_or(ESCAPE)?);
                        }
                        _ => return Err(ESCAPE.into()),
                    }
                }
                _ => return Err(CONTROL.into()),
            }
        }
    }

    fn hex_unit(&mut self) -> Option<u32> {
        let digits = self.text.get(self.position..self.position + 4)?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        self.position += 4;
        u32::from_str_radix(digits, 16).ok()
    }

    fn number(&mut self) -> Result<JsonNumber, String> {
        let start = self.position;
        let unexpected = |parser: &Self| {
            format!(
                "Unexpected {} while parsing number literal",
                parser.peek().unwrap_or(b'\n')
            )
        };
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.position += 1;
                if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    return Err("Number literal with leading zero".into());
                }
            }
            Some(b'1'..=b'9') => self.skip_digits(),
            _ => return Err(unexpected(self)),
        }
        if self.peek() == Some(b'.') {
            self.position += 1;
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(unexpected(self));
            }
            self.skip_digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.position += 1;
            }
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                let found = self.text[self.position..].chars().next().unwrap_or('\n');
                return Err(format!("Unexpected {found:?} while parsing number literal"));
            }
            self.skip_digits();
        }
        Ok(JsonNumber(self.text[start..self.position].to_owned()))
    }

    fn skip_digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(text: &str) -> Option<i64> {
        JsonNumber(text.to_owned()).integral()
    }

    #[test]
    fn numbers_are_integral_only_when_exactly_whole_and_in_range() {
        assert_eq!(number("1e3"), Some(1000));
        assert_eq!(number("12.30e1"), Some(123));
        assert_eq!(number("1230e-1"), Some(123));
        assert_eq!(number("-0.0"), Some(0));
        assert_eq!(number("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(number("1231e-1"), None);
        assert_eq!(number("1.00000000000000000001"), None);
        assert_eq!(number("9223372036854775808"), None);
        assert_eq!(number("1e400"), None);
        assert_eq!(number("1e-99999999999999999999"), None);
    }

    #[test]
    fn duplicate_keys_keep_the_first_member() {
        let value = parse(r#"{"a": 1, "a": 2}"#).unwrap();
        assert_eq!(value.get("a"), Some(&Json::Number(JsonNumber("1".into()))));
    }

    #[test]
    fn errors_use_reference_wording() {
        assert_eq!(
            parse("").unwrap_err(),
            "Unexpected end-of-input, expecting JSON value"
        );
        assert_eq!(
            parse(r#"[{"id":"a"},"#).unwrap_err(),
            "Unexpected end-of-input, expecting JSON value"
        );
        assert_eq!(
            parse(r#"[{"id":"a""#).unwrap_err(),
            "Unexpected end-of-input, expecting , or }"
        );
        assert_eq!(parse("[] x").unwrap_err(), "Trailing garbage");
        assert_eq!(
            parse("[01]").unwrap_err(),
            "Number literal with leading zero"
        );
        assert!(parse(&"[".repeat(MAX_DEPTH + 1)).is_err());
    }
}
