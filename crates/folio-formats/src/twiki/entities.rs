//! HTML character references as decoded by Pandoc 3.14's TWiki reader.

use crate::dokuwiki::uri::decode_reference;

/// Pandoc's `characterReference` at `at`: `&`, one or more non-space
/// characters, then `;`. Returns the end position and the decoded text.
pub(super) fn character_reference(input: &[char], at: usize) -> Option<(usize, String)> {
    if input.get(at) != Some(&'&') {
        return None;
    }
    let mut end = at + 1;
    while let Some(ch) = input.get(end) {
        if *ch == ';' && end > at + 1 {
            let body: String = input[at + 1..end].iter().collect();
            return decode_reference(&body).map(|text| (end + 1, text));
        }
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            return None;
        }
        end += 1;
    }
    None
}

/// Pandoc's `fromEntities`: replace every decodable `&name` up to the next
/// `;` or white space; the terminating `;` is optional and consumed.
pub(crate) fn from_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let end = after
            .find(|ch: char| ch == ';' || ch.is_whitespace())
            .unwrap_or(after.len());
        match decode_reference(&after[..end]) {
            Some(text) => {
                out.push_str(&text);
                let tail = &after[end..];
                rest = tail.strip_prefix(';').unwrap_or(tail);
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_references_follow_reference_replacement_rules() {
        assert_eq!(decode_reference("#65").as_deref(), Some("A"));
        assert_eq!(decode_reference("#x41").as_deref(), Some("A"));
        assert_eq!(decode_reference("#X41").as_deref(), Some("A"));
        assert_eq!(decode_reference("#0").as_deref(), Some("\u{fffd}"));
        assert_eq!(decode_reference("#xD800").as_deref(), Some("\u{fffd}"));
        assert_eq!(decode_reference("#1114112").as_deref(), Some("\u{fffd}"));
        assert_eq!(
            decode_reference("#99999999999999999999999").as_deref(),
            Some("\u{fffd}")
        );
        assert_eq!(decode_reference("#150").as_deref(), Some("\u{96}"));
        assert_eq!(decode_reference("#x"), None);
        assert_eq!(decode_reference("#xZZ"), None);
        assert_eq!(decode_reference("bogus"), None);
    }

    #[test]
    fn from_entities_keeps_unknown_references_literal() {
        assert_eq!(
            from_entities("a &lt; b &amp;amp; &bogus; & x"),
            "a < b &amp; &bogus; & x"
        );
        assert_eq!(from_entities("&lang;&hearts;"), "\u{27e8}\u{2665}");
        assert_eq!(from_entities("&amp x &#65 &amp"), "& x A &");
    }
}
