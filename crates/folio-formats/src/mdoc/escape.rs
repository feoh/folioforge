//! Roff escape sequences as interpreted by Pandoc 3.14's mdoc reader.
//!
//! Only the sequences observed against the reference are modelled.

use crate::roff::resolve_glyph;

/// The characters that are left of a text.
#[derive(Clone)]
struct Cursor<'a>(std::str::Chars<'a>);

impl Iterator for Cursor<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        self.0.next()
    }
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        self.0.as_str()
    }

    fn peek(&self) -> Option<char> {
        self.0.clone().next()
    }

    fn next_if(&mut self, accepts: impl FnOnce(char) -> bool) -> Option<char> {
        let next = self.peek().filter(|ch| accepts(*ch))?;
        self.0.next();
        Some(next)
    }
}

/// Skip a roff escape argument of the form `x`, `(xx` or `[...]`.
fn skip_name(chars: &mut Cursor<'_>) {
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

/// Take a quoted escape argument such as `'1m'`, if there is a complete one.
fn quoted(chars: &mut Cursor<'_>) -> Option<String> {
    let mut ahead = chars.clone();
    ahead.next_if(|ch| ch == '\'')?;
    let mut argument = String::new();
    loop {
        match ahead.next()? {
            '\'' => break,
            ch => argument.push(ch),
        }
    }
    *chars = ahead;
    Some(argument)
}

/// Skip a number with an optional sign.
fn skip_number(chars: &mut Cursor<'_>) {
    let mut ahead = chars.clone();
    ahead.next_if(|ch| matches!(ch, '+' | '-'));
    if ahead.peek().is_some_and(|ch| ch.is_ascii_digit()) {
        while ahead.next_if(|ch| ch.is_ascii_digit()).is_some() {}
        *chars = ahead;
    }
}

/// Escapes that are read with what belongs to them and do nothing.
const DOES_NOTHING: &str = "BDFHLMNORSVXYZbdfghklmnoprsuvwxz";

/// The escapes in a part of a line that do nothing or name no character, each
/// with the column, from 0, that Pandoc gives for it.
pub(super) fn skipped(raw: &str) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    unescape_with(raw, &mut |name, escape, start, output| {
        let shown = if DOES_NOTHING.contains(name) {
            // Pandoc calls `\n` by this name.
            Some(if name == 'n' { 'm' } else { name })
        } else {
            (matches!(name, '(' | '[' | 'C') && output == "\u{FFFD}").then_some(name)
        };
        if let Some(shown) = shown {
            let markup = format!("\\{shown}{escape}");
            let end = if shown == name && !DOES_NOTHING.contains(name) {
                escape.chars().count()
            } else {
                0
            };
            found.push((markup, start + 2 + end));
        }
    });
    found
}

/// Interpret the escapes in one text line or macro argument.
pub(super) fn unescape(raw: &str) -> String {
    unescape_with(raw, &mut |_, _, _, _| {})
}

/// Tell `visit` of each escape: its name, what belongs to it, the column of its
/// backslash and what it stands for.
fn unescape_with(raw: &str, visit: &mut dyn FnMut(char, &str, usize, &str)) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = Cursor(raw.chars());
    let mut column = 0;
    while let Some(ch) = chars.next() {
        column += 1;
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(escape) = chars.next() else {
            break;
        };
        let argument = chars.rest();
        let written = out.len();
        match escape {
            '\\' | 'e' => out.push('\\'),
            '-' => out.push('-'),
            ' ' => out.push(' '),
            '~' => out.push('\u{a0}'),
            '0' => out.push('\u{2007}'),
            '|' => out.push('\u{2006}'),
            '^' => out.push('\u{200a}'),
            't' => out.push('\t'),
            '&' | 'a' | 'c' | 'd' | 'p' | 'r' | 'u' | ')' | '/' | ',' | ':' | '%' | 'E' => {}
            '(' => {
                let name: String = chars.by_ref().take(2).collect();
                out.push_str(&resolve_glyph(&name));
            }
            '[' => {
                let mut name = String::new();
                for ch in chars.by_ref() {
                    if ch == ']' {
                        break;
                    }
                    name.push(ch);
                }
                out.push_str(&resolve_glyph(&name));
            }
            'F' | 'M' | 'V' | 'Y' | 'f' | 'g' | 'k' | 'm' | 'n' => skip_name(&mut chars),
            '*' => {}
            's' => match chars.peek() {
                Some('(' | '[') => skip_name(&mut chars),
                _ => skip_number(&mut chars),
            },
            'A' => match quoted(&mut chars) {
                // Strings are not defined here, so that the name is not one.
                Some(_) => {}
                None => out.push('A'),
            },
            'C' => match quoted(&mut chars) {
                Some(name) => out.push_str(&resolve_glyph(&name)),
                None => out.push('C'),
            },
            'B' | 'D' | 'H' | 'L' | 'N' | 'R' | 'S' | 'X' | 'Z' | 'b' | 'h' | 'l' | 'o' | 'v'
            | 'w' | 'x' => {
                quoted(&mut chars);
            }
            'O' => {
                chars.next_if(|ch| matches!(ch, '0' | '1'));
            }
            'z' => {
                chars.next();
            }
            other => out.push(other),
        }
        let argument = &argument[..argument.len() - chars.rest().len()];
        visit(escape, argument, column - 1, &out[written..]);
        column += 1 + argument.chars().count();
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
        assert_eq!(unescape(r"\u38283?\d\r\p"), "38283?");
        assert_eq!(unescape(r"a\C'em'b\hc\s-12d\kef"), "a\u{2014}bcdf");
    }
}
