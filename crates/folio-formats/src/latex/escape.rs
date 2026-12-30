//! Character escaping, labels and language names for LaTeX output.

use crate::tex_layout::Doc;
use crate::walk::{self, Part};
use folio_core::model::{Attr, Document, Inline};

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
    escape_characters(text.chars().map(|ch| (ch, None)), context, false)
}

/// Escape text with commands for accents and for letters outside ASCII.
pub(crate) fn escape_to_ascii(text: &str, context: Context) -> String {
    if context == Context::Code || text.is_ascii() {
        return escape(text, context);
    }
    let characters = decomposed(text).chars().collect::<Vec<_>>();
    let mut accents = characters
        .iter()
        .map(|ch| accent_command(*ch))
        .collect::<Vec<_>>();
    // An accent goes with the character before it, the last ones first.
    let mut bases = Vec::new();
    for index in (0..characters.len()).rev() {
        let accent = accents.get_mut(index + 1).and_then(Option::take);
        if accent.is_some() {
            bases.pop();
            accents[index] = None;
        }
        bases.push((characters[index], accent));
    }
    escape_characters(bases.into_iter().rev(), context, true)
}

/// The document with accents in its text as characters of their own.
pub(crate) fn decompose_text(document: &Document) -> Document {
    let mut document = document.clone();
    let decompose = |text: &mut String| {
        if !text.is_ascii() {
            *text = decomposed(text).into_owned();
        }
    };
    walk::document(&mut document, &mut |part| match part {
        Part::BlockAttributes(attr) | Part::FigureAttributes(attr) => {
            decompose(&mut attr.identifier);
        }
        Part::Inline(Inline::Str(text)) => decompose(text),
        Part::Inline(Inline::Code(attr, text)) => {
            decompose(&mut attr.identifier);
            decompose(text);
        }
        Part::Inline(Inline::Span(attr, _)) => decompose(&mut attr.identifier),
        Part::Inline(Inline::Link(attr, _, target) | Inline::Image(attr, _, target)) => {
            decompose(&mut attr.identifier);
            decompose(&mut target.url);
        }
        Part::Inline(_) | Part::RawBlock(_, _) => {}
    });
    document
}

/// The text with accents as characters of their own.
pub(crate) fn decomposed(text: &str) -> std::borrow::Cow<'_, str> {
    icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(text)
}

fn accent_command(ch: char) -> Option<&'static str> {
    Some(match ch {
        '\u{300}' | '\u{340}' => "\\`",
        '\u{301}' | '\u{341}' | '\u{344}' => "\\'",
        '\u{302}' => "\\^",
        '\u{303}' => "\\~",
        '\u{304}' => "\\=",
        '\u{306}' => "\\u",
        '\u{307}' => "\\.",
        '\u{308}' => "\\\"",
        '\u{309}' => "\\h",
        '\u{30a}' => "\\r",
        '\u{30b}' => "\\H",
        '\u{30c}' => "\\v",
        '\u{30d}' => "\\|",
        '\u{30e}' => "\\U",
        '\u{30f}' => "\\G",
        '\u{311}' => "\\f",
        '\u{323}' => "\\d",
        '\u{327}' => "\\c",
        '\u{328}' => "\\k",
        '\u{331}' => "\\b",
        '\u{361}' => "\\t",
        '\u{20dd}' => "\\textcircled",
        _ => return None,
    })
}

/// Commands for characters that `--ascii` replaces and TeX has a name for.
fn letter_command(ch: char) -> Option<&'static str> {
    Some(match ch {
        '\u{a3}' => "\\pounds",
        '\u{a9}' => "\\copyright",
        '\u{c6}' => "\\AE",
        '\u{d8}' => "\\O",
        '\u{df}' => "\\ss",
        '\u{e6}' => "\\ae",
        '\u{f8}' => "\\o",
        '\u{131}' => "\\i",
        '\u{141}' => "\\L",
        '\u{142}' => "\\l",
        '\u{152}' => "\\OE",
        '\u{153}' => "\\oe",
        '\u{237}' => "\\j",
        '\u{20ac}' => "\\euro",
        _ => return None,
    })
}

/// Escape characters, each with the accent command it goes in.
fn escape_characters(
    characters: impl Iterator<Item = (char, Option<&'static str>)>,
    context: Context,
    ascii: bool,
) -> String {
    let code = context == Context::Code;
    let smart = context == Context::Text;
    let mut out = String::new();
    let mut previous = None;
    let mut characters = characters.peekable();
    while let Some((ch, accent)) = characters.next() {
        let next = characters.peek().map(|(next, _)| *next);
        if let Some(accent) = accent {
            let base = escape(ch.encode_utf8(&mut [0; 4]), context);
            out.push_str(&format!("{accent}{{{base}}}"));
            previous = Some(ch);
            continue;
        }
        // A control word swallows following spaces and runs into letters.
        let word = |command: &str, out: &mut String| {
            out.push_str(command);
            match next {
                _ if code => out.push_str("{}"),
                None => out.push_str("{}"),
                // A space written as a command ends the word by itself.
                Some('\u{a0}' | '\u{202f}') => {}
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
            '-' if next == Some('-')
                || (smart && matches!(next, Some('\u{2013}' | '\u{2014}'))) =>
            {
                out.push_str("-\\/")
            }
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
            _ => match letter_command(ch).filter(|_| ascii) {
                Some(command) => word(command, &mut out),
                None => out.push(ch),
            },
        }
        previous = Some(ch);
    }
    out
}

pub(super) fn is_curly_quote(ch: char) -> bool {
    matches!(ch, '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}')
}

/// Escaped text whose spaces may break.
pub(crate) fn breakable(text: &str, context: Context, ascii: bool) -> Doc {
    let mut doc = Doc::empty();
    let escaped = if ascii {
        escape_to_ascii(text, context)
    } else {
        escape(text, context)
    };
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
    if is_uri {
        escape_fragment(target)
    } else {
        escape_fragment(&percent_decode(target))
    }
}

/// Text whose percent-encoding is valid UTF-8, decoded; any other as it is.
pub(crate) fn percent_decode(text: &str) -> String {
    String::from_utf8(percent_decoded_bytes(text)).unwrap_or_else(|_| text.to_owned())
}

/// Whether a link's text is its address, with either of them percent-encoded.
/// Encoded bytes that are not UTF-8 all count as the same character.
pub(crate) fn is_same_address(text: &str, address: &str) -> bool {
    String::from_utf8_lossy(&percent_decoded_bytes(text))
        == String::from_utf8_lossy(&percent_decoded_bytes(address))
}

fn percent_decoded_bytes(text: &str) -> Vec<u8> {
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
    decoded
}

/// A name safe inside `\label` and `\hyperref`: it is escaped like the fragment
/// of a link, and then anything unusual becomes `ux` and its code point.
pub(crate) fn label(identifier: &str) -> String {
    let escaped = escape_fragment(identifier);
    let mut out = String::with_capacity(escaped.len());
    for ch in escaped.chars() {
        if ch.is_ascii_alphanumeric() || "_-+=:;.".contains(ch) {
            out.push(ch);
        } else {
            out.push_str(&format!("ux{:x}", u32::from(ch)));
        }
    }
    out
}

fn escape_fragment(identifier: &str) -> String {
    let mut escaped = String::with_capacity(identifier.len());
    for ch in identifier.chars() {
        match ch {
            '\\' => escaped.push('/'),
            '#' => escaped.push_str("\\#"),
            '%' => escaped.push_str("\\%"),
            '{' | '}' | '[' | ']' | '^' | '|' | '`' => percent(ch, &mut escaped),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// The `babel` name of an element's `lang` attribute.
pub(crate) fn babel_language(attr: &Attr) -> Option<&'static str> {
    let (_, tag) = attr.key_values.iter().find(|(key, _)| key == "lang")?;
    babel_name(tag)
}

pub(crate) fn babel_name(tag: &str) -> Option<&'static str> {
    let mut parts = tag.split(['-', '_']);
    let language = parts.next()?.to_ascii_lowercase();
    let rest: Vec<&str> = parts.collect();
    let has = |wanted: &str| rest.iter().any(|part| part.eq_ignore_ascii_case(wanted));
    Some(match language.as_str() {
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
        "zh" if has("Hans") && has("HK") => "chinese-hans-hk",
        "zh" if has("Hans") => "chinese-hans",
        "zh" if has("Hant") && has("HK") => "chinese-hant-hk",
        "zh" if has("Hant") && has("MO") => "chinese-hant-mo",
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
        "gez" | "ti" => "ethiopic",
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
        assert_eq!(label("bad}\\x y"), "badux5cux257Dux2fxux20y");
    }

    #[test]
    fn urls_are_percent_encoded_for_tex() {
        assert_eq!(url("a{b}#c%20 \\"), "a\\%7Bb\\%7D\\#c\\%20\\%20/");
        assert_eq!(image_source("a%20b#{"), "a b\\#\\%7B");
        assert_eq!(image_source("%5Ba^\\].png"), "\\%5Ba\\%5E/\\%5D.png");
    }

    #[test]
    fn image_sources_keep_white_space() {
        assert_eq!(image_source("\n#.b"), "\n\\#.b");
        assert_eq!(image_source("a\tb c"), "a\tb c");
        assert_eq!(image_source("http://e/\nb"), "http://e/\nb");
    }

    #[test]
    fn language_tags_match_in_any_case_and_with_underscores() {
        assert_eq!(babel_name("en_US"), Some("american"));
        assert_eq!(babel_name("PT-br"), Some("brazilian"));
        assert_eq!(babel_name("xx"), None);
    }
}
