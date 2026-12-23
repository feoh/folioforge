//! Character escaping, labels and language names for LaTeX output.

use crate::tex_layout::Doc;
use folio_core::model::Attr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Context {
    Text,
    /// Text whose quotation marks, dashes and ellipses are written as they are.
    Unsmart,
    /// Inside `\texttt`, where typographic replacements must not happen.
    Code,
}

/// Escape text. Spaces stay as they are in [`Context::Text`].
pub(crate) fn escape(text: &str, context: Context) -> String {
    let code = context == Context::Code;
    let smart = context == Context::Text;
    let mut out = String::with_capacity(text.len());
    let mut previous = None;
    let mut characters = text.chars().peekable();
    while let Some(ch) = characters.next() {
        let next = characters.peek().copied();
        // A control word swallows following spaces and runs into letters.
        let word = |command: &str, out: &mut String| {
            out.push_str(command);
            match next {
                _ if code => out.push_str("{}"),
                None => out.push_str("{}"),
                Some(next) if next.is_whitespace() => out.push_str("{}"),
                Some(next) if next.is_alphabetic() => out.push(' '),
                Some(_) => {}
            }
        };
        match ch {
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '$' => out.push_str("\\$"),
            '%' => out.push_str("\\%"),
            '&' => out.push_str("\\&"),
            '_' => out.push_str("\\_"),
            '#' => out.push_str("\\#"),
            '^' => out.push_str("\\^{}"),
            '[' => out.push_str("{[}"),
            ']' => out.push_str("{]}"),
            '~' => word("\\textasciitilde", &mut out),
            '\\' => word("\\textbackslash", &mut out),
            '|' => word("\\textbar", &mut out),
            '<' => word("\\textless", &mut out),
            '>' => word("\\textgreater", &mut out),
            '\'' => word("\\textquotesingle", &mut out),
            '`' if code => word("\\textasciigrave", &mut out),
            // Keep `?` and `!` from forming a ligature with the quote.
            '`' if matches!(previous, Some('?' | '!')) => out.push_str("{\\kern0pt}`"),
            '-' if next == Some('-') => out.push_str("-\\/"),
            '\u{a0}' => out.push('~'),
            '\u{ad}' => out.push_str("\\-"),
            '\u{200b}' => out.push_str("\\hspace{0pt}"),
            '\u{202f}' => out.push_str("\\,"),
            ' ' if code => out.push_str("\\ "),
            '\u{2026}' if smart => word("\\ldots", &mut out),
            '\u{2013}' if smart => out.push_str("--"),
            '\u{2014}' if smart => out.push_str("---"),
            '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}' if smart => {
                out.push_str(match ch {
                    '\u{2018}' => "`",
                    '\u{2019}' => "'",
                    '\u{201c}' => "``",
                    _ => "''",
                });
                if next.is_some_and(is_curly_quote) {
                    out.push_str("\\,");
                }
            }
            _ => out.push(ch),
        }
        previous = Some(ch);
    }
    out
}

fn is_curly_quote(ch: char) -> bool {
    matches!(ch, '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}')
}

/// Escaped text whose spaces may break.
pub(crate) fn breakable(text: &str) -> Doc {
    let mut doc = Doc::empty();
    let escaped = escape(text, Context::Text);
    for (index, word) in escaped.split([' ', '\n']).enumerate() {
        if index > 0 {
            doc.push(Doc::space());
        }
        doc.push(Doc::text(word));
    }
    doc
}

/// A link target: percent-encoded, with TeX's own special characters escaped.
pub(crate) fn url(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    for ch in target.chars() {
        match ch {
            '#' => out.push_str("\\#"),
            '%' => out.push_str("\\%"),
            '\\' => out.push('/'),
            '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`' => percent(ch, &mut out),
            _ if ch.is_whitespace() => percent(ch, &mut out),
            _ if ch.is_control() => percent(ch, &mut out),
            _ => out.push(ch),
        }
    }
    out
}

fn percent(ch: char, out: &mut String) {
    let mut buffer = [0; 4];
    for byte in ch.encode_utf8(&mut buffer).bytes() {
        out.push_str(&format!("\\%{byte:02X}"));
    }
}

/// A local path or URI for `\includegraphics`, which keeps spaces.
pub(crate) fn image_source(target: &str) -> String {
    let is_uri = target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "+-.".contains(ch))
    });
    let decoded = if is_uri {
        target.to_owned()
    } else {
        percent_decode(target)
    };
    let mut out = String::with_capacity(decoded.len());
    for ch in decoded.chars() {
        match ch {
            '#' => out.push_str("\\#"),
            '%' => out.push_str("\\%"),
            '\\' => out.push('/'),
            '{' => out.push_str("\\%7B"),
            '}' => out.push_str("\\%7D"),
            _ if ch.is_control() => percent(ch, &mut out),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        if let Some(byte) = hex {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| text.to_owned())
}

/// A name safe inside `\label` and `\hyperref`: anything unusual becomes
/// `ux` and its code point.
pub(crate) fn label(identifier: &str) -> String {
    let mut out = String::with_capacity(identifier.len());
    for ch in identifier.chars() {
        if ch.is_ascii_alphanumeric() || "_-+=:;.".contains(ch) {
            out.push(ch);
        } else {
            out.push_str(&format!("ux{:x}", u32::from(ch)));
        }
    }
    out
}

/// The `babel` name of an element's `lang` attribute.
pub(crate) fn babel_language(attr: &Attr) -> Option<&'static str> {
    let (_, tag) = attr.key_values.iter().find(|(key, _)| key == "lang")?;
    babel_name(tag)
}

pub(crate) fn babel_name(tag: &str) -> Option<&'static str> {
    let mut parts = tag.split('-');
    let language = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let has = |wanted: &str| rest.iter().any(|part| part.eq_ignore_ascii_case(wanted));
    Some(match language {
        "de" if has("1901") && has("AT") => "austrian",
        "de" if has("1901") && has("CH") => "swissgerman",
        "de" if has("1901") => "german",
        "de" if has("AT") => "naustrian",
        "de" if has("CH") => "nswissgerman",
        "de" => "ngerman",
        "en" if has("US") => "american",
        "en" if has("GB") || has("UK") => "british",
        "en" if has("AU") => "australian",
        "en" if has("CA") => "canadian",
        "en" if has("NZ") => "newzealand",
        "en" => "english",
        "pt" if has("BR") => "brazilian",
        "pt" => "portuguese",
        "sr" if has("Cyrl") => "serbianc",
        "sr" => "serbian",
        "zh" if has("Hans") => "chinese-hans",
        "zh" if has("Hant") && has("HK") => "chinese-hant-hk",
        "zh" if has("Hant") => "chinese-hant",
        "zh" => "chinese",
        "el" if has("polyton") => "polytonicgreek",
        "el" => "greek",
        "af" => "afrikaans",
        "am" => "amharic",
        "ar" => "arabic",
        "as" => "assamese",
        "ast" => "asturian",
        "bg" => "bulgarian",
        "bn" => "bengali",
        "bo" => "tibetan",
        "br" => "breton",
        "ca" => "catalan",
        "cop" => "coptic",
        "cs" => "czech",
        "cy" => "welsh",
        "da" => "danish",
        "dsb" => "lowersorbian",
        "dv" => "divehi",
        "eo" => "esperanto",
        "es" => "spanish",
        "et" => "estonian",
        "eu" => "basque",
        "fa" => "persian",
        "fi" => "finnish",
        "fr" => "french",
        "fur" => "friulan",
        "ga" => "irish",
        "gd" => "scottish",
        "gl" => "galician",
        "grc" => "ancientgreek",
        "gu" => "gujarati",
        "he" => "hebrew",
        "hi" => "hindi",
        "hr" => "croatian",
        "hsb" => "uppersorbian",
        "hu" => "magyar",
        "hy" => "armenian",
        "ia" | "ie" => "interlingua",
        "id" => "indonesian",
        "is" => "icelandic",
        "it" => "italian",
        "ja" => "japanese",
        "km" => "khmer",
        "kmr" => "kurmanji",
        "kn" => "kannada",
        "ko" => "korean",
        "la" => "latin",
        "lo" => "lao",
        "lt" => "lithuanian",
        "lv" => "latvian",
        "ml" => "malayalam",
        "mn" => "mongolian",
        "mr" => "marathi",
        "nb" | "no" => "norsk",
        "nl" => "dutch",
        "nn" => "nynorsk",
        "nqo" => "nko",
        "oc" => "occitan",
        "or" => "oriya",
        "pa" => "punjabi",
        "pl" => "polish",
        "pms" => "piedmontese",
        "rm" => "romansh",
        "ro" => "romanian",
        "ru" => "russian",
        "sa" => "sanskrit",
        "se" => "samin",
        "sk" => "slovak",
        "sl" => "slovene",
        "sq" => "albanian",
        "sv" => "swedish",
        "syr" => "syriac",
        "ta" => "tamil",
        "te" => "telugu",
        "th" => "thai",
        "ti" => "ethiopic",
        "tk" => "turkmen",
        "tr" => "turkish",
        "uk" => "ukrainian",
        "ur" => "urdu",
        "vi" => "vietnamese",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_words_are_separated_from_what_follows() {
        assert_eq!(
            escape("<a> ~1\\", Context::Text),
            "\\textless a\\textgreater{} \\textasciitilde1\\textbackslash{}"
        );
        assert_eq!(escape("<a", Context::Code), "\\textless{}a");
    }

    #[test]
    fn labels_cannot_leave_their_group() {
        assert_eq!(label("bad}\\x y"), "badux7dux5cxux20y");
    }

    #[test]
    fn urls_are_percent_encoded_for_tex() {
        assert_eq!(url("a{b}#c%20 \\"), "a\\%7Bb\\%7D\\#c\\%20\\%20/");
        assert_eq!(image_source("a%20b#{"), "a b\\#\\%7B");
    }
}
