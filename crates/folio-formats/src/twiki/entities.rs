//! HTML character references as decoded by Pandoc 3.14's TWiki reader.
//!
//! Numeric references are complete. Named references cover the HTML 4.01
//! set plus the HTML5 ASCII-punctuation and upper-case aliases; other HTML5
//! names are left as literal text (a documented limitation).

/// Decode the reference body between `&` and `;` (for example `amp`, `#65`,
/// `#x41`). Returns the replacement text, or `None` when Pandoc would leave
/// the reference literal.
pub(super) fn decode(body: &str) -> Option<char> {
    if let Some(number) = body.strip_prefix('#') {
        let value = if let Some(hex) = number
            .strip_prefix('x')
            .or_else(|| number.strip_prefix('X'))
        {
            parse_digits(hex, 16)?
        } else {
            parse_digits(number, 10)?
        };
        return Some(
            u32::try_from(value)
                .ok()
                .filter(|code| *code != 0)
                .and_then(char::from_u32)
                .unwrap_or('\u{fffd}'),
        );
    }
    named(body)
}

/// Pandoc's `characterReference` at `at`: `&`, one or more non-space
/// characters, then `;`, decoding to the first character of the reference.
/// Returns the end position and the character.
pub(super) fn character_reference(input: &[char], at: usize) -> Option<(usize, char)> {
    if input.get(at) != Some(&'&') {
        return None;
    }
    let mut end = at + 1;
    while let Some(ch) = input.get(end) {
        if *ch == ';' && end > at + 1 {
            let body: String = input[at + 1..end].iter().collect();
            return decode(&body).map(|ch| (end + 1, ch));
        }
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            return None;
        }
        end += 1;
    }
    None
}

fn parse_digits(text: &str, radix: u32) -> Option<u64> {
    if text.is_empty() || !text.chars().all(|ch| ch.is_digit(radix)) {
        return None;
    }
    let mut value: u64 = 0;
    for ch in text.chars() {
        // Saturate: any out-of-range value decodes to U+FFFD.
        value = value
            .saturating_mul(u64::from(radix))
            .saturating_add(u64::from(ch.to_digit(radix)?));
    }
    Some(value)
}

/// Pandoc's `fromEntities`: replace every decodable `&name` up to the next
/// `;` or white space; the terminating `;` is optional and consumed.
pub(super) fn from_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let end = after
            .find(|ch: char| ch == ';' || ch.is_whitespace())
            .unwrap_or(after.len());
        match decode(&after[..end]) {
            Some(ch) => {
                out.push(ch);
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

fn named(name: &str) -> Option<char> {
    let code = match name {
        "quot" | "QUOT" => 34,
        "amp" | "AMP" => 38,
        "apos" => 39,
        "lt" | "LT" => 60,
        "gt" | "GT" => 62,
        "Tab" => 9,
        "NewLine" => 10,
        "excl" => 33,
        "num" => 35,
        "dollar" => 36,
        "percnt" => 37,
        "lpar" => 40,
        "rpar" => 41,
        "ast" | "midast" => 42,
        "plus" => 43,
        "comma" => 44,
        "period" => 46,
        "sol" => 47,
        "colon" => 58,
        "semi" => 59,
        "equals" => 61,
        "quest" => 63,
        "commat" => 64,
        "lsqb" | "lbrack" => 91,
        "bsol" => 92,
        "rsqb" | "rbrack" => 93,
        "Hat" => 94,
        "lowbar" | "UnderBar" => 95,
        "grave" | "DiacriticalGrave" => 96,
        "lcub" | "lbrace" => 123,
        "verbar" | "vert" | "VerticalLine" => 124,
        "rcub" | "rbrace" => 125,
        "nbsp" | "NonBreakingSpace" => 160,
        "iexcl" => 161,
        "cent" => 162,
        "pound" => 163,
        "curren" => 164,
        "yen" => 165,
        "brvbar" => 166,
        "sect" => 167,
        "uml" | "Dot" | "die" | "DoubleDot" => 168,
        "copy" | "COPY" => 169,
        "ordf" => 170,
        "laquo" => 171,
        "not" => 172,
        "shy" => 173,
        "reg" | "REG" | "circledR" => 174,
        "macr" | "strns" => 175,
        "deg" => 176,
        "plusmn" | "pm" | "PlusMinus" => 177,
        "sup2" => 178,
        "sup3" => 179,
        "acute" | "DiacriticalAcute" => 180,
        "micro" => 181,
        "para" => 182,
        "middot" | "centerdot" | "CenterDot" => 183,
        "cedil" | "Cedilla" => 184,
        "sup1" => 185,
        "ordm" => 186,
        "raquo" => 187,
        "frac14" => 188,
        "frac12" | "half" => 189,
        "frac34" => 190,
        "iquest" => 191,
        "Agrave" => 192,
        "Aacute" => 193,
        "Acirc" => 194,
        "Atilde" => 195,
        "Auml" => 196,
        "Aring" | "angst" => 197,
        "AElig" => 198,
        "Ccedil" => 199,
        "Egrave" => 200,
        "Eacute" => 201,
        "Ecirc" => 202,
        "Euml" => 203,
        "Igrave" => 204,
        "Iacute" => 205,
        "Icirc" => 206,
        "Iuml" => 207,
        "ETH" => 208,
        "Ntilde" => 209,
        "Ograve" => 210,
        "Oacute" => 211,
        "Ocirc" => 212,
        "Otilde" => 213,
        "Ouml" => 214,
        "times" => 215,
        "Oslash" => 216,
        "Ugrave" => 217,
        "Uacute" => 218,
        "Ucirc" => 219,
        "Uuml" => 220,
        "Yacute" => 221,
        "THORN" => 222,
        "szlig" => 223,
        "agrave" => 224,
        "aacute" => 225,
        "acirc" => 226,
        "atilde" => 227,
        "auml" => 228,
        "aring" => 229,
        "aelig" => 230,
        "ccedil" => 231,
        "egrave" => 232,
        "eacute" => 233,
        "ecirc" => 234,
        "euml" => 235,
        "igrave" => 236,
        "iacute" => 237,
        "icirc" => 238,
        "iuml" => 239,
        "eth" => 240,
        "ntilde" => 241,
        "ograve" => 242,
        "oacute" => 243,
        "ocirc" => 244,
        "otilde" => 245,
        "ouml" => 246,
        "divide" | "div" => 247,
        "oslash" => 248,
        "ugrave" => 249,
        "uacute" => 250,
        "ucirc" => 251,
        "uuml" => 252,
        "yacute" => 253,
        "thorn" => 254,
        "yuml" => 255,
        "OElig" => 338,
        "oelig" => 339,
        "Scaron" => 352,
        "scaron" => 353,
        "Yuml" => 376,
        "fnof" => 402,
        "circ" => 710,
        "tilde" | "DiacriticalTilde" => 732,
        "Alpha" => 913,
        "Beta" => 914,
        "Gamma" => 915,
        "Delta" => 916,
        "Epsilon" => 917,
        "Zeta" => 918,
        "Eta" => 919,
        "Theta" => 920,
        "Iota" => 921,
        "Kappa" => 922,
        "Lambda" => 923,
        "Mu" => 924,
        "Nu" => 925,
        "Xi" => 926,
        "Omicron" => 927,
        "Pi" => 928,
        "Rho" => 929,
        "Sigma" => 931,
        "Tau" => 932,
        "Upsilon" => 933,
        "Phi" => 934,
        "Chi" => 935,
        "Psi" => 936,
        "Omega" | "ohm" => 937,
        "alpha" => 945,
        "beta" => 946,
        "gamma" => 947,
        "delta" => 948,
        "epsilon" | "epsi" => 949,
        "zeta" => 950,
        "eta" => 951,
        "theta" => 952,
        "iota" => 953,
        "kappa" => 954,
        "lambda" => 955,
        "mu" => 956,
        "nu" => 957,
        "xi" => 958,
        "omicron" => 959,
        "pi" => 960,
        "rho" => 961,
        "sigmaf" | "sigmav" | "varsigma" => 962,
        "sigma" => 963,
        "tau" => 964,
        "upsilon" | "upsi" => 965,
        "phi" => 966,
        "chi" => 967,
        "psi" => 968,
        "omega" => 969,
        "thetasym" | "thetav" | "vartheta" => 977,
        "upsih" | "Upsi" => 978,
        "piv" | "varpi" => 982,
        "ensp" => 8194,
        "emsp" => 8195,
        "thinsp" | "ThinSpace" => 8201,
        "zwnj" => 8204,
        "zwj" => 8205,
        "lrm" => 8206,
        "rlm" => 8207,
        "hyphen" | "dash" => 8208,
        "ndash" => 8211,
        "mdash" => 8212,
        "lsquo" | "OpenCurlyQuote" => 8216,
        "rsquo" | "rsquor" | "CloseCurlyQuote" => 8217,
        "sbquo" | "lsquor" => 8218,
        "ldquo" | "OpenCurlyDoubleQuote" => 8220,
        "rdquo" | "rdquor" | "CloseCurlyDoubleQuote" => 8221,
        "bdquo" | "ldquor" => 8222,
        "dagger" => 8224,
        "Dagger" | "ddagger" => 8225,
        "bull" | "bullet" => 8226,
        "hellip" | "mldr" => 8230,
        "permil" => 8240,
        "prime" => 8242,
        "Prime" => 8243,
        "lsaquo" => 8249,
        "rsaquo" => 8250,
        "oline" | "OverBar" => 8254,
        "frasl" => 8260,
        "euro" => 8364,
        "image" | "Im" | "imagpart" | "Ifr" => 8465,
        "weierp" | "wp" => 8472,
        "real" | "Re" | "realpart" | "Rfr" => 8476,
        "trade" | "TRADE" => 8482,
        "alefsym" | "aleph" => 8501,
        "larr" | "leftarrow" | "LeftArrow" | "slarr" | "ShortLeftArrow" => 8592,
        "uarr" | "uparrow" | "UpArrow" | "ShortUpArrow" => 8593,
        "rarr" | "rightarrow" | "RightArrow" | "srarr" | "ShortRightArrow" => 8594,
        "darr" | "downarrow" | "DownArrow" | "ShortDownArrow" => 8595,
        "harr" | "leftrightarrow" | "LeftRightArrow" => 8596,
        "crarr" => 8629,
        "lArr" | "Leftarrow" | "DoubleLeftArrow" => 8656,
        "uArr" | "Uparrow" | "DoubleUpArrow" => 8657,
        "rArr" | "Rightarrow" | "Implies" | "DoubleRightArrow" => 8658,
        "dArr" | "Downarrow" | "DoubleDownArrow" => 8659,
        "hArr" | "Leftrightarrow" | "DoubleLeftRightArrow" | "iff" => 8660,
        "forall" | "ForAll" => 8704,
        "part" | "PartialD" => 8706,
        "exist" | "Exists" => 8707,
        "empty" | "emptyset" | "emptyv" | "varnothing" => 8709,
        "nabla" | "Del" => 8711,
        "isin" | "isinv" | "Element" | "in" => 8712,
        "notin" | "NotElement" | "notinva" => 8713,
        "ni" | "niv" | "ReverseElement" | "SuchThat" => 8715,
        "prod" | "Product" => 8719,
        "sum" | "Sum" => 8721,
        "minus" => 8722,
        "lowast" => 8727,
        "radic" | "Sqrt" => 8730,
        "prop" | "propto" | "Proportional" | "vprop" | "varpropto" => 8733,
        "infin" => 8734,
        "ang" | "angle" => 8736,
        "and" | "wedge" => 8743,
        "or" | "vee" => 8744,
        "cap" => 8745,
        "cup" => 8746,
        "int" | "Integral" => 8747,
        "there4" | "therefore" | "Therefore" => 8756,
        "sim" | "Tilde" | "thksim" | "thicksim" => 8764,
        "cong" | "TildeFullEqual" => 8773,
        "asymp" | "ap" | "TildeTilde" | "approx" | "thkap" | "thickapprox" => 8776,
        "ne" | "NotEqual" => 8800,
        "equiv" | "Congruent" => 8801,
        "le" | "leq" => 8804,
        "ge" | "geq" | "GreaterEqual" => 8805,
        "sub" | "subset" => 8834,
        "sup" | "supset" | "Superset" => 8835,
        "nsub" => 8836,
        "sube" | "subseteq" | "SubsetEqual" => 8838,
        "supe" | "supseteq" | "SupersetEqual" => 8839,
        "oplus" | "CirclePlus" => 8853,
        "otimes" | "CircleTimes" => 8855,
        "perp" | "bottom" | "bot" | "UpTee" => 8869,
        "sdot" => 8901,
        "lceil" | "LeftCeiling" => 8968,
        "rceil" | "RightCeiling" => 8969,
        "lfloor" | "LeftFloor" => 8970,
        "rfloor" | "RightFloor" => 8971,
        "lang" | "langle" | "LeftAngleBracket" => 10216,
        "rang" | "rangle" | "RightAngleBracket" => 10217,
        "loz" | "lozenge" => 9674,
        "spades" | "spadesuit" => 9824,
        "clubs" | "clubsuit" => 9827,
        "hearts" | "heartsuit" => 9829,
        "diams" | "diamondsuit" => 9830,
        "check" | "checkmark" => 10003,
        "cross" => 10007,
        "star" => 9734,
        "starf" | "bigstar" => 9733,
        "phone" => 9742,
        "female" => 9792,
        "male" => 9794,
        "flat" => 9837,
        "natural" | "natur" => 9838,
        "sharp" => 9839,
        _ => return None,
    };
    char::from_u32(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_references_follow_reference_replacement_rules() {
        assert_eq!(decode("#65"), Some('A'));
        assert_eq!(decode("#x41"), Some('A'));
        assert_eq!(decode("#X41"), Some('A'));
        assert_eq!(decode("#0"), Some('\u{fffd}'));
        assert_eq!(decode("#xD800"), Some('\u{fffd}'));
        assert_eq!(decode("#1114112"), Some('\u{fffd}'));
        assert_eq!(decode("#99999999999999999999999"), Some('\u{fffd}'));
        assert_eq!(decode("#150"), Some('\u{96}'));
        assert_eq!(decode("#x"), None);
        assert_eq!(decode("#xZZ"), None);
        assert_eq!(decode("bogus"), None);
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
