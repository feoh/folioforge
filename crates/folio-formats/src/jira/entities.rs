//! Character references understood by the Jira reader.
//!
//! Jira entity names are letters only, so the table holds every HTML5 named
//! reference spelled with ASCII letters. Decimal references decode to their
//! code point (U+FFFD when invalid); hexadecimal forms and unknown names stay
//! literal, as in the reference.

include!("entity_table.rs");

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
    NAMED
        .binary_search_by(|(candidate, _)| (*candidate).cmp(name))
        .ok()
        .map(|index| NAMED[index].1.to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn named_table_is_sorted_for_binary_search() {
        assert!(super::NAMED.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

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
