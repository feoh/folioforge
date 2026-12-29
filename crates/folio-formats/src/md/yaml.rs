//! YAML metadata shared by the Markdown and CommonMark readers.
use std::collections::BTreeMap;

/// How deep the values of a metadata file may be nested.
const MAX_FILE_DEPTH: usize = 64;

/// A YAML node reduced to what document metadata distinguishes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    Sequence(Vec<Value>),
    Mapping(BTreeMap<String, Value>),
}

/// Split a leading metadata block: the YAML text and the block's length.
pub(crate) fn metadata_block(source: &str) -> Option<(&str, usize)> {
    let first_end = source.find('\n')?;
    if source[..first_end].trim_end() != "---" {
        return None;
    }
    let start = first_end + 1;
    if source[start..].split('\n').next()?.trim().is_empty() {
        return None;
    }
    let mut at = start;
    while at < source.len() {
        let end = source[at..]
            .find('\n')
            .map_or(source.len(), |length| at + length);
        let line = &source[at..end];
        if (line.starts_with("---") || line.starts_with("...")) && line[3..].trim().is_empty() {
            return Some((&source[start..at], (end + 1).min(source.len())));
        }
        at = end + 1;
    }
    None
}

/// Parse a metadata mapping. `None` means valid YAML that is not a mapping.
pub(crate) fn mapping(source: &str) -> Result<Option<BTreeMap<String, Value>>, String> {
    match convert(parsed(source)?)? {
        Value::Null => Ok(Some(BTreeMap::new())),
        Value::Mapping(entries) => Ok(Some(entries)),
        _ => Ok(None),
    }
}

/// Parse a whole YAML file, of which only the first document counts, though the
/// others must be valid too. A tag asks for code or a type, so a file from the
/// user may not have one.
pub(crate) fn file(source: &str) -> Result<Value, String> {
    let value = parsed(source)?;
    // After `...` the parser wants another `---`, unlike Pandoc's.
    let checked = source.split("\n...").next().unwrap_or(source);
    for document in serde_yaml::Deserializer::from_str(checked).skip(1) {
        <serde::de::IgnoredAny as serde::Deserialize>::deserialize(document)
            .map_err(|error| describe(&error.to_string()))?;
    }
    refuse_tags(&value, 0)?;
    convert(value)
}

fn refuse_tags(value: &serde_yaml::Value, depth: usize) -> Result<(), String> {
    if depth > MAX_FILE_DEPTH {
        return Err(format!("nesting exceeds {MAX_FILE_DEPTH} levels"));
    }
    match value {
        serde_yaml::Value::Tagged(_) => Err("tagged YAML values are not supported".to_owned()),
        serde_yaml::Value::Sequence(items) => items
            .iter()
            .try_for_each(|item| refuse_tags(item, depth + 1)),
        serde_yaml::Value::Mapping(entries) => entries
            .values()
            .try_for_each(|item| refuse_tags(item, depth + 1)),
        _ => Ok(()),
    }
}

fn parsed(source: &str) -> Result<serde_yaml::Value, String> {
    let normalized = normalize_plain_numbers(source, WholeNumbers::Short)?;
    // The parser limits how many nodes aliases repeat, not how much text. What
    // it cannot read here, it reports below.
    if source.contains('*')
        && let Ok(TextBytes(bytes)) = first_document(&normalized)
        && !crate::repetition::may_copy(bytes.saturating_sub(source.len()))
    {
        return Err("aliases repeat more text than the limit allows".to_owned());
    }
    first_document(&normalized).map_err(|error| describe(&error.to_string()))
}

fn first_document<T: serde::de::DeserializeOwned>(source: &str) -> Result<T, serde_yaml::Error> {
    match serde_yaml::Deserializer::from_str(source).next() {
        Some(document) => T::deserialize(document),
        None => serde_yaml::from_str(source),
    }
}

/// How Pandoc writes a whole number that does not fit into 64 bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WholeNumbers {
    /// With an exponent, in metadata.
    Short,
    /// With all digits, in the variables of a defaults file.
    AllDigits,
}

/// Normalize only complete plain YAML numeric values before YAML 1.2 parses
/// them. Quotes, tags, keys, comments, block scalars, and continued scalars
/// keep their source spelling.
///
/// # Errors
///
/// If a number has an exponent that Pandoc refuses.
pub fn normalize_plain_numbers(
    source: &str,
    whole_numbers: WholeNumbers,
) -> Result<String, String> {
    let mut out_of_range = None;
    let normalized = normalize_numbers(source, whole_numbers, &mut out_of_range);
    match out_of_range {
        None => Ok(normalized),
        Some(number) => Err(format!(
            "the exponent of the number is out of the range from -{MAX_EXPONENT} to {MAX_EXPONENT}, quote the value if it is a string, e.g. '{number}'"
        )),
    }
}

/// The first number that Pandoc refuses goes to `out_of_range`.
fn normalize_numbers(
    source: &str,
    whole_numbers: WholeNumbers,
    out_of_range: &mut Option<String>,
) -> String {
    let mut output = String::with_capacity(source.len());
    let mut at = 0;
    let mut flow = Vec::new();
    let mut quote = None;
    let mut block_indent = None;
    let mut continuation_indent = None;
    let mut value_expected = true;
    let mut tagged_value = false;
    let mut explicit_key = false;
    while at < source.len() {
        let end = source[at..]
            .find('\n')
            .map_or(source.len(), |length| at + length);
        let line_end = if end < source.len() { end + 1 } else { end };
        let line = &source[at..end];
        let indent = line
            .bytes()
            .take_while(|byte| *byte == b' ' || *byte == b'\t')
            .count();
        let content = line[indent..].trim_end_matches('\r');
        if let Some(parent) = block_indent {
            if content.is_empty() || indent > parent {
                output.push_str(&source[at..line_end]);
                at = line_end;
                continue;
            }
            block_indent = None;
        }
        if let Some(parent) = continuation_indent {
            if content.is_empty() || content.starts_with('#') || indent > parent {
                output.push_str(&source[at..line_end]);
                at = line_end;
                continue;
            }
            continuation_indent = None;
        }
        if flow.is_empty() && quote.is_none() {
            value_expected = true;
        }
        let mut index = 0;
        // Where the innermost key or list mark of the line stands. What continues
        // its value is indented more.
        let mut mark = indent;
        let mut block_header = false;
        while index < line.len() {
            let byte = line.as_bytes()[index];
            if let Some(delimiter) = quote {
                let character = line[index..].chars().next().expect("index is in the line");
                output.push(character);
                index += character.len_utf8();
                if delimiter == b'"' && character == '\\' {
                    if index < line.len() {
                        let escaped = line[index..].chars().next().expect("index is in the line");
                        output.push(escaped);
                        index += escaped.len_utf8();
                    }
                } else if character as u32 == u32::from(delimiter) {
                    if delimiter == b'\'' && line.as_bytes().get(index) == Some(&b'\'') {
                        output.push('\'');
                        index += 1;
                    } else {
                        quote = None;
                    }
                }
                continue;
            }
            if byte == b'#' && (index == 0 || line.as_bytes()[index - 1].is_ascii_whitespace()) {
                output.push_str(&line[index..]);
                index = line.len();
                break;
            }
            if byte == b'\'' || byte == b'"' {
                if flow.is_empty() && value_expected {
                    mark = index;
                }
                quote = Some(byte);
                value_expected = false;
                output.push(byte as char);
                index += 1;
                continue;
            }
            if byte == b'[' || byte == b'{' {
                flow.push(byte);
                value_expected = true;
                output.push(byte as char);
                index += 1;
                continue;
            }
            if byte == b']' || byte == b'}' {
                flow.pop();
                value_expected = false;
                output.push(byte as char);
                index += 1;
                continue;
            }
            if byte == b',' && !flow.is_empty() {
                value_expected = true;
                output.push(',');
                index += 1;
                continue;
            }
            // In a flow mapping no space is needed after a quoted key.
            let follows_quote =
                !flow.is_empty() && index > 0 && matches!(line.as_bytes()[index - 1], b'"' | b'\'');
            if byte == b':' && (follows_quote || colon_delimits(line, index)) {
                explicit_key = false;
                value_expected = true;
                output.push(':');
                index += 1;
                continue;
            }
            if value_expected
                && byte == b'?'
                && line
                    .as_bytes()
                    .get(index + 1)
                    .is_none_or(u8::is_ascii_whitespace)
            {
                output.push('?');
                explicit_key = true;
                value_expected = true;
                index += 1;
                continue;
            }
            if flow.is_empty()
                && value_expected
                && line[index..].starts_with('-')
                && line
                    .as_bytes()
                    .get(index + 1)
                    .is_none_or(u8::is_ascii_whitespace)
            {
                output.push('-');
                mark = index;
                index += 1;
                value_expected = true;
                continue;
            }
            if value_expected && (byte == b'!' || byte == b'&') {
                let token_end = plain_token_end(line, index);
                output.push_str(&line[index..token_end]);
                tagged_value = byte == b'!';
                value_expected = true;
                index = token_end;
                continue;
            }
            if value_expected && byte == b'*' {
                let token_end = plain_token_end(line, index);
                output.push_str(&line[index..token_end]);
                value_expected = false;
                index = token_end;
                continue;
            }
            if value_expected {
                let token_end = plain_token_end(line, index);
                if token_end > index {
                    let token = &line[index..token_end];
                    let key = line[token_end..].trim_start().starts_with(':')
                        && colon_delimits(
                            line,
                            token_end + line[token_end..].len()
                                - line[token_end..].trim_start().len(),
                        );
                    let rest = line[token_end..].trim_start();
                    let complete = key
                        || rest.is_empty()
                        || rest.starts_with('#')
                        || (!flow.is_empty() && rest.starts_with([',', ']', '}']));
                    let continues = !key
                        && rest.is_empty()
                        && plain_continues(source, line_end, mark, !flow.is_empty());
                    if block_scalar_header(line, index, token_end) {
                        output.push_str(&line[index..token_end]);
                        block_indent = Some(mark);
                        block_header = true;
                        tagged_value = false;
                    } else if key || explicit_key {
                        if flow.is_empty() {
                            mark = index;
                        }
                        // Pandoc keeps the spelling of a key, whatever its type.
                        if !tagged_value && resolves_to_other_type(token) {
                            output.push('\'');
                            output.push_str(token);
                            output.push('\'');
                        } else {
                            output.push_str(token);
                        }
                        if key {
                            explicit_key = false;
                        }
                        tagged_value = false;
                    } else if tagged_value {
                        output.push_str(token);
                        tagged_value = false;
                    } else if !complete || continues {
                        output.push_str(token);
                    } else if let Some(special) = special_number(token) {
                        output.push_str(special);
                    } else if let Some(number) = normalize_yaml_number(token) {
                        if exponent_is_out_of_range(&number) {
                            out_of_range.get_or_insert_with(|| token.to_owned());
                        }
                        let number = match whole_numbers {
                            WholeNumbers::AllDigits if out_of_range.is_none() => {
                                variable_number(&number)
                            }
                            _ => number,
                        };
                        if number.contains('e') || number == "0.0" || number.len() > 18 {
                            output.push('\'');
                            output.push_str(&number);
                            output.push('\'');
                        } else {
                            output.push_str(&number);
                        }
                    } else if pandoc_text_number(token) {
                        output.push('\'');
                        output.push_str(token);
                        output.push('\'');
                    } else {
                        output.push_str(token);
                    }
                    if continues {
                        continuation_indent = Some(mark);
                    }
                    value_expected = false;
                    index = token_end;
                    continue;
                }
            }
            if !byte.is_ascii_whitespace() {
                value_expected = false;
            }
            let character = line[index..].chars().next().expect("index is in the line");
            output.push(character);
            index += character.len_utf8();
        }
        if index < line.len() {
            output.push_str(&line[index..]);
        }
        if line_end > end {
            output.push('\n');
        }
        if block_header {
            value_expected = false;
        }
        at = line_end;
    }
    output
}

fn plain_token_end(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    let mut end = start;
    while end < bytes.len() {
        let byte = bytes[end];
        if byte.is_ascii_whitespace() || matches!(byte, b',' | b']' | b'}') {
            break;
        }
        if byte == b':' && colon_delimits(line, end) {
            break;
        }
        if byte == b'#' && (end == start || bytes[end - 1].is_ascii_whitespace()) {
            break;
        }
        end += 1;
    }
    end
}

fn colon_delimits(line: &str, at: usize) -> bool {
    line.as_bytes()
        .get(at + 1)
        .is_none_or(|next| next.is_ascii_whitespace() || matches!(next, b',' | b']' | b'}'))
}

fn block_scalar_header(line: &str, start: usize, end: usize) -> bool {
    let token = &line[start..end];
    let Some(marker) = token.as_bytes().first() else {
        return false;
    };
    if !matches!(marker, b'|' | b'>') {
        return false;
    }
    token.as_bytes()[1..]
        .iter()
        .all(|byte| matches!(byte, b'+' | b'-' | b'0'..=b'9'))
}

fn plain_continues(source: &str, next: usize, parent_indent: usize, in_flow: bool) -> bool {
    let mut at = next;
    while at < source.len() {
        let end = source[at..]
            .find('\n')
            .map_or(source.len(), |length| at + length);
        let line = &source[at..end];
        let indent = line
            .bytes()
            .take_while(|byte| *byte == b' ' || *byte == b'\t')
            .count();
        let rest = line[indent..].trim_end_matches('\r');
        if !rest.is_empty() && !rest.starts_with('#') {
            return if in_flow {
                !rest.starts_with([',', ']', '}'])
            } else {
                indent > parent_indent
            };
        }
        at = (end + 1).min(source.len());
    }
    false
}

fn resolves_to_other_type(token: &str) -> bool {
    matches!(
        token,
        "~" | "null" | "Null" | "NULL" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
    ) || normalize_yaml_number(token).is_some()
}

fn pandoc_text_number(token: &str) -> bool {
    let unsigned = token.strip_prefix(['+', '-']).unwrap_or(token);
    (unsigned.starts_with("0b") || unsigned.starts_with("0B"))
        && unsigned[2..].bytes().all(|byte| byte.is_ascii_digit())
        || unsigned.contains('_')
            && unsigned
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'_')
}

/// What Pandoc reads for infinity and for what is not a number.
fn special_number(token: &str) -> Option<&'static str> {
    Some(match token {
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => "'+inf'",
        "-.inf" | "-.Inf" | "-.INF" => "'-inf'",
        ".nan" | ".NaN" | ".NAN" => "~",
        _ => return None,
    })
}

/// The largest exponent of a number that Pandoc reads.
const MAX_EXPONENT: i64 = 1000;

/// Whether a number as Pandoc prints it has an exponent that Pandoc refuses.
fn exponent_is_out_of_range(number: &str) -> bool {
    number.split_once('e').is_some_and(|(_, exponent)| {
        exponent
            .parse::<i64>()
            .map_or(true, |exponent| exponent.abs() > MAX_EXPONENT)
    })
}

/// The exponent of a number. One of more digits than any real one is cut, so
/// that sums with it cannot overflow.
fn exponent(text: &str) -> Option<i64> {
    const LIMIT: i64 = 1 << 40;
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value = digits
        .parse::<i64>()
        .map_or(LIMIT, |value| value.min(LIMIT));
    Some(if text.starts_with('-') { -value } else { value })
}

/// A number as Pandoc prints it.
fn normalize_yaml_number(token: &str) -> Option<String> {
    let (negative, unsigned) = match token.strip_prefix('-') {
        Some(unsigned) => (true, unsigned),
        None => (false, token.strip_prefix('+').unwrap_or(token)),
    };
    let sign = |digits: String| {
        if negative && digits != "0" {
            format!("-{digits}")
        } else {
            digits
        }
    };
    if let Some(digits) = unsigned
        .strip_prefix("0x")
        .or_else(|| unsigned.strip_prefix("0X"))
    {
        let number = u128::from_str_radix(digits, 16).ok()?.to_string();
        return normalize_yaml_number(&sign(number));
    }
    if let Some(digits) = unsigned
        .strip_prefix("0o")
        .or_else(|| unsigned.strip_prefix("0O"))
    {
        let number = u128::from_str_radix(digits, 8).ok()?.to_string();
        return normalize_yaml_number(&sign(number));
    }
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, power)) => (mantissa, Some(exponent(power)?)),
        None => (unsigned, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    if whole.is_empty() && fraction.is_none_or(str::is_empty) {
        return None;
    }
    if !whole.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.is_some_and(|fraction| !fraction.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let fraction = fraction.unwrap_or_default();
    let mut digits = format!("{whole}{fraction}");
    let mut point = whole.len() as i64 + exponent.unwrap_or(0);
    let leading = digits.bytes().take_while(|byte| *byte == b'0').count();
    if leading == digits.len() {
        return Some("0".into());
    }
    digits.drain(..leading);
    point -= leading as i64;
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let whole_number = point >= digits.len() as i64;
    // A whole number of 64 bits is written out.
    let is_short = |digits: &str| {
        point < 19 || point == 19 && sign(format!("{digits:0<19}")).parse::<i64>().is_ok()
    };
    if !(whole_number && is_short(&digits) || !whole_number && (0..=7).contains(&point)) {
        let fraction = if digits.len() > 1 { &digits[1..] } else { "0" };
        return Some(sign(format!("{}.{fraction}e{}", &digits[..1], point - 1)));
    }
    let plain = if point <= 0 {
        format!("0.{}{}", "0".repeat((-point) as usize), digits)
    } else if point as usize >= digits.len() {
        format!("{}{}", digits, "0".repeat(point as usize - digits.len()))
    } else {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    };
    Some(sign(plain))
}

/// A number as the variables of a defaults file show it: a whole one with all
/// digits, a fraction with those that a 64-bit float keeps.
fn variable_number(number: &str) -> String {
    let float = number.parse::<f64>().ok();
    let Some((mantissa, exponent)) = number.split_once('e') else {
        return match float {
            Some(value) if number.contains('.') => value.to_string(),
            _ => number.to_owned(),
        };
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let fraction = fraction.trim_end_matches('0');
    if let Ok(exponent) = exponent.parse::<usize>()
        && fraction.len() <= exponent
    {
        return format!("{whole}{fraction:0<exponent$}");
    }
    let Some(value) = float else {
        return number.to_owned();
    };
    if value == 0.0 {
        return "0.0".into();
    }
    let text = format!("{value:e}");
    match text.split_once('e') {
        Some((digits, exponent)) if !digits.contains('.') => format!("{digits}.0e{exponent}"),
        _ => text,
    }
}

/// The bytes of text in a YAML document with its aliases followed. Reading it
/// copies no text.
struct TextBytes(usize);

impl<'de> serde::Deserialize<'de> for TextBytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Count;

        impl<'de> serde::de::Visitor<'de> for Count {
            type Value = TextBytes;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a YAML value")
            }
            fn visit_unit<E>(self) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_bool<E>(self, _: bool) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_i64<E>(self, _: i64) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_u64<E>(self, _: u64) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_f64<E>(self, _: f64) -> Result<TextBytes, E> {
                Ok(TextBytes(0))
            }
            fn visit_str<E>(self, text: &str) -> Result<TextBytes, E> {
                Ok(TextBytes(text.len()))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut items: A,
            ) -> Result<TextBytes, A::Error> {
                let mut total = 0_usize;
                while let Some(TextBytes(bytes)) = items.next_element()? {
                    total = total.saturating_add(bytes);
                }
                Ok(TextBytes(total))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut entries: A,
            ) -> Result<TextBytes, A::Error> {
                let mut total = 0_usize;
                while let Some((TextBytes(key), TextBytes(value))) = entries.next_entry()? {
                    total = total.saturating_add(key).saturating_add(value);
                }
                Ok(TextBytes(total))
            }
            fn visit_enum<A: serde::de::EnumAccess<'de>>(
                self,
                tagged: A,
            ) -> Result<TextBytes, A::Error> {
                use serde::de::VariantAccess;
                let (TextBytes(_), value) = tagged.variant()?;
                value.newtype_variant()
            }
        }

        deserializer.deserialize_any(Count)
    }
}

/// Name the commonest mistake, an unclosed flow collection, as Pandoc does.
fn describe(message: &str) -> String {
    let problem = if message.contains("did not find expected ',' or ']'") {
        "unterminated flow sequence: "
    } else if message.contains("did not find expected ',' or '}'") {
        "unterminated flow mapping: "
    } else {
        ""
    };
    format!("{problem}{message}")
}

fn convert_mapping(entries: serde_yaml::Mapping) -> Result<BTreeMap<String, Value>, String> {
    entries
        .into_iter()
        // Pandoc leaves fields whose name ends in `_` to other programs.
        .filter(|(key, _)| !key.as_str().is_some_and(|key| key.ends_with('_')))
        .map(|(key, value)| {
            let key = match convert(key)? {
                Value::Text(text) => text,
                Value::Null => "null".to_owned(),
                Value::Bool(value) => value.to_string(),
                Value::Number(number) => number,
                Value::Sequence(_) => {
                    return Err("expected a scalar key, but got a list".to_owned());
                }
                Value::Mapping(_) => {
                    return Err("expected a scalar key, but got a mapping".to_owned());
                }
            };
            Ok((key, convert(value)?))
        })
        .collect()
}

fn convert(value: serde_yaml::Value) -> Result<Value, String> {
    Ok(match value {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(value) => Value::Bool(value),
        serde_yaml::Value::Number(number) => Value::Number(number_text(&number)),
        serde_yaml::Value::String(text) => Value::Text(text),
        serde_yaml::Value::Sequence(items) => {
            Value::Sequence(items.into_iter().map(convert).collect::<Result<_, _>>()?)
        }
        serde_yaml::Value::Mapping(entries) => Value::Mapping(convert_mapping(entries)?),
        serde_yaml::Value::Tagged(tagged) => convert(tagged.value)?,
    })
}

/// Whole numbers print without a fraction.
fn number_text(number: &serde_yaml::Number) -> String {
    match number.as_f64() {
        Some(value) if number.is_f64() && value.fract() == 0.0 && value.abs() < 1e15 => {
            format!("{value:.0}")
        }
        _ => number.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, mapping};
    use crate::repetition::CopyBudget;
    use std::collections::BTreeMap;

    #[test]
    fn text_that_aliases_repeat_is_charged_before_it_is_copied() {
        let source = "tide: &tide \"west quay\"\nlist: [*tide, *tide, !note *tide]\n";
        // An alias cannot carry a tag; the parser reports that itself.
        assert!(mapping(source).is_err());
        let source = format!(
            "tide: &tide \"{}\"\nlist: [*tide, *tide]\n",
            "x".repeat(100)
        );
        let read = |bytes| {
            let budget = CopyBudget::new(bytes);
            budget.within(|| mapping(&source))
        };
        assert!(read(300).is_ok());
        assert!(read(20).unwrap_err().contains("aliases"));
        let tagged = "tide: !note &tide [a, {b: 1.5, c: true, d: ~}]\nagain: *tide\n";
        assert!(mapping(tagged).unwrap().is_some());
    }

    #[test]
    fn numeric_date_values_keep_their_yaml_type() {
        let mapped = mapping("plain: 0999\nquoted: '0999'\nvalid: 2001\n")
            .unwrap()
            .unwrap();
        assert_eq!(mapped["plain"], Value::Number("999".into()));
        assert_eq!(mapped["quoted"], Value::Text("0999".into()));
        assert_eq!(mapped["valid"], Value::Number("2001".into()));
    }

    #[test]
    fn exponents_beyond_a_thousand_are_errors() {
        for number in [
            "1e1001",
            "1e-1001",
            "123.45e999",
            ".5e2000",
            "1e9223372036854775807",
            "-1e-9223372036854775808",
            "1e99999999999999999999",
        ] {
            for source in [format!("a: {number}\n"), format!("a: [1, {number}]\n")] {
                let error = mapping(&source).unwrap_err();
                assert!(
                    error.contains("out of the range from -1000 to 1000"),
                    "{error}"
                );
            }
            assert!(mapping(&format!("a: '{number}'\n{number}: b\n")).is_ok());
        }
        for number in ["1e1000", "1e-1000", "0e5000", "1e2000 x"] {
            assert!(mapping(&format!("a: {number}\n")).is_ok(), "{number}");
        }
    }

    #[test]
    fn numbers_print_as_whole_numbers_decimals_or_with_an_exponent() {
        for (source, expected) in [
            ("1e3", "1000"),
            ("1e18", "1000000000000000000"),
            ("1e19", "1.0e19"),
            ("12345678901234567890", "1.234567890123456789e19"),
            ("1234567.5", "1234567.5"),
            ("12345678.5", "1.23456785e7"),
            ("0.1", "0.1"),
            ("0.05", "5.0e-2"),
            ("-1.25e-3", "-1.25e-3"),
            ("0.0", "0"),
        ] {
            let mapped = mapping(&format!("a: {source}\n")).unwrap().unwrap();
            let (Value::Number(text) | Value::Text(text)) = &mapped["a"] else {
                panic!("{source} was {:?}", mapped["a"]);
            };
            assert_eq!(text, expected, "{source}");
        }
    }

    #[test]
    fn plain_numbers_change_only_when_the_yaml_scalar_is_complete() {
        let source = "plain: 007\nplus: +07\nshort: 08\nnegative: -07\nzero: 00\nnegative-zero: -0\ndecimal: 00.5\nfraction: 01.5\nexponent: 01e3\noctal: 0o17\nhex: 0x1F\nlarge: 99999999999999999999\nunderscore: 0_7\nunderscored: 1_000\nbinary: 0b11\nquoted: \"007\"\ntagged: !!str 007\nanchored: &x 007\nflow: [01, 02]\nflow-map: {a: 01}\nitems:\n  - 01\n  - a: 02\n  -   03\n01: key\n? 02\n: explicit key\nblock: |\n  time: 007\n  more: 01\ncontinued: 0999\n  more\n";
        let mapped = mapping(source).unwrap().unwrap();
        let number = |key| match &mapped[key] {
            Value::Number(number) => number.as_str(),
            other => panic!("{key} was {other:?}"),
        };
        assert_eq!(number("plain"), "7");
        assert_eq!(number("plus"), "7");
        assert_eq!(number("short"), "8");
        assert_eq!(number("negative"), "-7");
        assert_eq!(number("zero"), "0");
        assert_eq!(number("negative-zero"), "0");
        assert_eq!(number("decimal"), "0.5");
        assert_eq!(number("fraction"), "1.5");
        assert_eq!(number("exponent"), "1000");
        assert_eq!(number("octal"), "15");
        assert_eq!(number("hex"), "31");
        assert_eq!(
            mapped["large"],
            Value::Text("9.9999999999999999999e19".into())
        );
        assert_eq!(mapped["underscore"], Value::Text("0_7".into()));
        assert_eq!(mapped["underscored"], Value::Text("1_000".into()));
        assert_eq!(mapped["binary"], Value::Text("0b11".into()));
        assert_eq!(mapped["quoted"], Value::Text("007".into()));
        assert_eq!(mapped["tagged"], Value::Text("007".into()));
        assert_eq!(number("anchored"), "7");
        assert_eq!(
            mapped["flow"],
            Value::Sequence(vec![Value::Number("1".into()), Value::Number("2".into())])
        );
        assert_eq!(
            mapped["flow-map"],
            Value::Mapping(BTreeMap::from([("a".into(), Value::Number("1".into()))]))
        );
        assert_eq!(mapped["01"], Value::Text("key".into()));
        assert_eq!(mapped["02"], Value::Text("explicit key".into()));
        assert!(
            matches!(&mapped["block"], Value::Text(text) if text.contains("time: 007") && text.contains("more: 01"))
        );
        assert!(
            matches!(&mapped["continued"], Value::Text(text) if text.contains("0999") && text.contains("more"))
        );
        let Value::Sequence(items) = &mapped["items"] else {
            panic!("items was not a list");
        };
        assert_eq!(items[0], Value::Number("1".into()));
        assert_eq!(
            items[1],
            Value::Mapping(BTreeMap::from([("a".into(), Value::Number("2".into()))]))
        );
        assert_eq!(items[2], Value::Number("3".into()));
    }

    #[test]
    fn flow_sibling_aliases_and_literal_alias_like_text_are_accepted() {
        let source = "ports: [&port quay, *port, *port]\nlabel: '*port &port' # *port &other\n";
        let budget = CopyBudget::new(0);
        let mapped = budget.clone().within(|| mapping(source)).unwrap().unwrap();
        assert!(!budget.is_exceeded());
        assert_eq!(
            mapped["ports"],
            Value::Sequence(vec![Value::Text("quay".into()); 3])
        );
        assert_eq!(mapped["label"], Value::Text("*port &port".into()));
    }
}
