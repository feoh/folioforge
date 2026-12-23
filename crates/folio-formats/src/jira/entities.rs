//! Character references understood by the Jira reader.
//!
//! Jira entity names are the HTML5 names spelled with ASCII letters only. Decimal references decode to their
//! code point (U+FFFD when invalid); hexadecimal forms and unknown names stay
//! literal, as in the reference.

use crate::dokuwiki::entities::named_character_reference;

/// Decode the body of `&name;` or `&#digits;`; `None` keeps it literal.
pub(super) fn decode(name: &str) -> Option<String> {
    if let Some(digits) = name.strip_prefix('#') {
        let code = digits
            .bytes()
            .try_fold(0u32, |value, digit| {
                value.checked_mul(10)?.checked_add(u32::from(digit - b'0'))
            })
            .unwrap_or(u32::MAX);
        let decoded = char::from_u32(code)
            .filter(|c| *c != '\0')
            .unwrap_or('\u{FFFD}');
        return Some(decoded.to_string());
    }
    let is_word = name
        .chars()
        .all(|character| character.is_ascii_alphabetic());
    named_character_reference(name)
        .filter(|_| is_word)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_html5_names_and_decimal_references() {
        assert_eq!(super::decode("check").as_deref(), Some("\u{2713}"));
        assert_eq!(super::decode("AMP").as_deref(), Some("&"));
        assert_eq!(super::decode("#65").as_deref(), Some("A"));
        assert_eq!(super::decode("#0").as_deref(), Some("\u{FFFD}"));
        assert_eq!(super::decode("#99999999999").as_deref(), Some("\u{FFFD}"));
        assert_eq!(super::decode("unknown"), None);
    }
}
