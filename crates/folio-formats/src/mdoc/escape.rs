//! Roff escape sequences as interpreted by Pandoc 3.14's mdoc reader.
//!
//! Only the sequences observed against the reference are modelled; glyph
//! names the table does not know become U+FFFD, as in the reference.

/// `\(xx` / `\[xx]` glyph names, with the code points the reference emits.
const GLYPHS: &[(&str, &str)] = &[
    ("!=", "\u{2260}"),
    ("'e", "\u{e9}"),
    ("+-", "\u{b1}"),
    (",c", "\u{e7}"),
    ("->", "\u{2192}"),
    (":a", "\u{e4}"),
    (":o", "\u{f6}"),
    (":u", "\u{fc}"),
    ("<-", "\u{2190}"),
    ("<=", "\u{2264}"),
    ("<>", "\u{2194}"),
    ("==", "\u{2261}"),
    (">=", "\u{2265}"),
    ("*a", "\u{3b1}"),
    ("*b", "\u{3b2}"),
    ("*p", "\u{3c0}"),
    ("12", "\u{bd}"),
    ("14", "\u{bc}"),
    ("34", "\u{be}"),
    ("CR", "\u{21b5}"),
    ("Eu", "\u{20ac}"),
    ("Fc", "\u{bb}"),
    ("Fo", "\u{ab}"),
    ("OK", "\u{2713}"),
    ("Po", "\u{a3}"),
    ("S1", "\u{b9}"),
    ("S2", "\u{b2}"),
    ("S3", "\u{b3}"),
    ("Ye", "\u{a5}"),
    ("^e", "\u{ea}"),
    ("`e", "\u{e8}"),
    ("aq", "'"),
    ("at", "@"),
    ("ap", "\u{223c}"),
    ("ba", "|"),
    ("bq", "\u{201a}"),
    ("br", "\u{2502}"),
    ("bu", "\u{b7}"),
    ("bv", "\u{23aa}"),
    ("ci", "\u{25cb}"),
    ("co", "\u{a9}"),
    ("cq", "\u{2019}"),
    ("ct", "\u{a2}"),
    ("dA", "\u{21d3}"),
    ("da", "\u{2193}"),
    ("dd", "\u{2021}"),
    ("de", "\u{b0}"),
    ("dg", "\u{2020}"),
    ("di", "\u{f7}"),
    ("dq", "\""),
    ("em", "\u{2014}"),
    ("en", "\u{2013}"),
    ("eq", "="),
    ("fc", "\u{203a}"),
    ("ff", "\u{fb00}"),
    ("fi", "\u{fb01}"),
    ("fl", "\u{fb02}"),
    ("fm", "\u{2032}"),
    ("fo", "\u{2039}"),
    ("ga", "`"),
    ("hA", "\u{21d4}"),
    ("ha", "^"),
    ("hy", "\u{2010}"),
    ("if", "\u{221e}"),
    ("lA", "\u{21d0}"),
    ("lB", "["),
    ("lC", "{"),
    ("la", "\u{27e8}"),
    ("lh", "\u{261c}"),
    ("lq", "\u{201c}"),
    ("lz", "\u{25ca}"),
    ("mi", "\u{2212}"),
    ("mu", "\u{d7}"),
    ("no", "\u{ac}"),
    ("oq", "\u{2018}"),
    ("or", "|"),
    ("pc", "\u{b7}"),
    ("pl", "+"),
    ("ps", "\u{b6}"),
    ("pt", "\u{221d}"),
    ("rA", "\u{21d2}"),
    ("rB", "]"),
    ("rC", "}"),
    ("ra", "\u{27e9}"),
    ("rg", "\u{ae}"),
    ("rh", "\u{261e}"),
    ("rn", "\u{203e}"),
    ("rq", "\u{201d}"),
    ("rs", "\\"),
    ("ru", "_"),
    ("sc", "\u{a7}"),
    ("sd", "\u{2033}"),
    ("sh", "#"),
    ("sl", "/"),
    ("sq", "\u{25a1}"),
    ("ss", "\u{df}"),
    ("tf", "\u{2234}"),
    ("ti", "~"),
    ("tm", "\u{2122}"),
    ("uA", "\u{21d1}"),
    ("ua", "\u{2191}"),
    ("ul", "_"),
    ("~n", "\u{f1}"),
    ("~~", "\u{2248}"),
];

const REPLACEMENT: char = '\u{fffd}';

fn glyph(name: &str, out: &mut String) {
    if let Some((_, value)) = GLYPHS.iter().find(|(glyph, _)| *glyph == name) {
        out.push_str(value);
        return;
    }
    if let Some(hex) = name.strip_prefix('u')
        && (4..=6).contains(&hex.len())
        && hex.chars().all(|ch| ch.is_ascii_hexdigit())
        && let Some(ch) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
    {
        out.push(ch);
        return;
    }
    out.push(REPLACEMENT);
}

/// Skip a roff escape argument of the form `x`, `(xx` or `[...]`.
fn skip_name(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('(') => {
            chars.next();
            chars.next();
        }
        Some('[') => {
            for ch in chars.by_ref() {
                if ch == ']' {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// Skip a delimited escape argument such as `'1m'`.
fn skip_delimited(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if let Some(delimiter) = chars.next() {
        for ch in chars.by_ref() {
            if ch == delimiter {
                break;
            }
        }
    }
}

/// Interpret the escapes in one text line or macro argument.
pub(super) fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(escape) = chars.next() else {
            break;
        };
        match escape {
            '\\' | 'e' => out.push('\\'),
            '-' => out.push('-'),
            ' ' => out.push(' '),
            '~' => out.push('\u{a0}'),
            '0' => out.push('\u{2007}'),
            '|' => out.push('\u{2006}'),
            '^' => out.push('\u{200a}'),
            '&' | 'c' | ')' | '/' | ',' | ':' | '%' | 'E' => {}
            '(' => {
                let name: String = chars.by_ref().take(2).collect();
                glyph(&name, &mut out);
            }
            '[' => {
                let mut name = String::new();
                for ch in chars.by_ref() {
                    if ch == ']' {
                        break;
                    }
                    name.push(ch);
                }
                glyph(&name, &mut out);
            }
            'f' | 'n' => skip_name(&mut chars),
            '*' => {}
            's' => {
                if matches!(chars.peek(), Some('+' | '-')) {
                    chars.next();
                }
                match chars.peek() {
                    Some('(' | '[') => skip_name(&mut chars),
                    Some(ch) if ch.is_ascii_digit() => {
                        chars.next();
                    }
                    _ => {}
                }
            }
            'h' | 'v' | 'w' | 'N' => skip_delimited(&mut chars),
            'z' | 'k' => {
                chars.next();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::unescape;

    #[test]
    fn unescape_matches_reference_samples() {
        assert_eq!(
            unescape(r"a \- b \(em c \e d \&."),
            "a - b \u{2014} c \\ d ."
        );
        assert_eq!(unescape(r"\fBbold\fP \f[I]x\f(CWy"), "bold xy");
        assert_eq!(unescape(r"\*(Lqq\*(Rq"), "(Lqq(Rq");
        assert_eq!(unescape(r"\[u00E9]\[em]\(zz"), "\u{e9}\u{2014}\u{fffd}");
        assert_eq!(unescape(r"a\s+2b\s0c\s[12]d"), "abcd");
        assert_eq!(unescape(r"a\h'1m'b\v'1'c\w'xx'd\N'65'"), "abcd");
        assert_eq!(
            unescape(r"x\~y\0z\|w\^v"),
            "x\u{a0}y\u{2007}z\u{2006}w\u{200a}v"
        );
        assert_eq!(unescape("trailing\\"), "trailing");
    }
}
