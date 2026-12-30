//! Line lexer for mdoc source: splits input into text, blank and macro
//! lines and macro lines into arguments, the way Pandoc 3.14's mdoc reader
//! tokenizes them (delimiters and callable macro names are recognised
//! whether or not the argument is quoted; `\&` defeats both).
use super::ParseError;
use super::escape::{self, unescape};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Line {
    /// A text line, with any `\"` comment removed; escapes are still raw.
    Text(String),
    /// An empty or whitespace-only line.
    Blank,
    /// A control line with no effect: `.` alone or a `.\"` comment.
    Empty,
    Macro(MacroLine),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MacroLine {
    pub(super) name: String,
    pub(super) args: Vec<String>,
    pub(super) number: usize,
}

/// One argument of a macro line, classified for inline parsing.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    Lit(String),
    Open(String),
    Close(String),
    Middle(String),
    Macro(String),
}

impl Tok {
    pub(super) fn is_lit(&self) -> bool {
        matches!(self, Tok::Lit(_))
    }

    /// The literal text of the token, as used where macros are not parsed.
    pub(super) fn text(&self) -> &str {
        match self {
            Tok::Lit(text)
            | Tok::Open(text)
            | Tok::Close(text)
            | Tok::Middle(text)
            | Tok::Macro(text) => text,
        }
    }
}

/// Macros that are recognised when they appear as arguments of another
/// macro line.
const CALLABLE: &[&str] = &[
    "Ac", "Ad", "An", "Ao", "Ap", "Aq", "Ar", "At", "Bc", "Bo", "Bq", "Brc", "Bro", "Brq", "Bsx",
    "Bx", "Cd", "Cm", "Dc", "Do", "Dq", "Dv", "Dx", "Ec", "Em", "En", "Eo", "Er", "Es", "Ev", "Fa",
    "Fc", "Fl", "Fn", "Fr", "Ft", "Fx", "Ic", "In", "Li", "Lk", "Ms", "Mt", "Nm", "No", "Ns", "Nx",
    "Oc", "Oo", "Op", "Ot", "Ox", "Pa", "Pc", "Pf", "Po", "Pq", "Qc", "Ql", "Qo", "Qq", "Sc", "So",
    "Sq", "St", "Sx", "Sy", "Ta", "Tn", "Ux", "Va", "Vt", "Xc", "Xo", "Xr",
];

pub(super) fn classify(raw: &str) -> Tok {
    match raw {
        "(" | "[" => Tok::Open(raw.to_owned()),
        "." | "," | ":" | ";" | ")" | "]" | "?" | "!" => Tok::Close(raw.to_owned()),
        "|" => Tok::Middle(raw.to_owned()),
        _ if CALLABLE.contains(&raw) => Tok::Macro(raw.to_owned()),
        _ => Tok::Lit(unescape(raw)),
    }
}

pub(super) fn tokens(args: &[String]) -> Vec<Tok> {
    args.iter().map(|arg| classify(arg)).collect()
}

/// Remove a `\"` or `\#` comment, skipping over other escapes. The second
/// kind takes the line end with it, which the flag tells.
fn strip_comment(line: &str) -> (&str, bool) {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            if let Some(mark @ (b'"' | b'#')) = bytes.get(index + 1) {
                return (&line[..index], *mark == b'#');
            }
            // The argument of an escape can be a backslash.
            let takes_backslash = bytes
                .get(index + 1)
                .is_some_and(|name| b"FMVYfgkmnz".contains(name))
                && bytes.get(index + 2) == Some(&b'\\');
            index += if takes_backslash { 3 } else { 2 };
        } else {
            index += 1;
        }
    }
    (line, false)
}

/// Split the source into lines. Escapes that do nothing are recorded in
/// `skipped`, if there is one, with their line and column from 0.
pub(super) fn lex(
    source: &str,
    mut skipped: Option<&mut Vec<(String, usize, usize)>>,
) -> Result<Vec<Line>, ParseError> {
    let mut note = |line: usize, start: usize, text: &str| {
        if let Some(skipped) = &mut skipped {
            let found = escape::skipped(text).into_iter();
            skipped.extend(found.map(|(markup, column)| (markup, line, start + column)));
        }
    };
    let mut lines = Vec::new();
    let mut source_lines = source.lines().enumerate();
    while let Some((index, raw)) = source_lines.next() {
        let number = index + 1;
        if let Some(control) = raw.strip_prefix('.') {
            let (control, _) = strip_comment(control);
            if control.trim().is_empty() {
                lines.push(Line::Empty);
                continue;
            }
            if control.starts_with([' ', '\t']) {
                return Err(ParseError::new(
                    number,
                    "unexpected ' ' after the control dot",
                ));
            }
            let (name, rest) = control.split_once([' ', '\t']).unwrap_or((control, ""));
            let args = split_args(rest, number)?;
            note(
                index,
                control.chars().count() - rest.chars().count() + 1,
                rest,
            );
            lines.push(Line::Macro(MacroLine {
                name: name.to_owned(),
                args,
                number,
            }));
        } else {
            let (text, mut is_open) = strip_comment(raw);
            note(index, 0, text);
            let mut text = text.to_owned();
            while is_open && let Some((index, next)) = source_lines.next() {
                let (more, continues) = strip_comment(next);
                note(index, 0, more);
                text.push_str(more);
                is_open = continues;
            }
            if raw.trim().is_empty() {
                lines.push(Line::Blank);
            } else if text.trim().is_empty() {
                lines.push(Line::Empty);
            } else {
                lines.push(Line::Text(text));
            }
        }
    }
    Ok(lines)
}

/// Split macro arguments on unescaped blanks; `"..."` quotes an argument
/// and `""` inside quotes is a literal quote.
fn split_args(rest: &str, number: usize) -> Result<Vec<String>, ParseError> {
    let mut args = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.next_if(|ch| matches!(ch, ' ' | '\t')).is_some() {}
        let Some(&first) = chars.peek() else {
            break;
        };
        let mut arg = String::new();
        if first == '"' {
            chars.next();
            loop {
                match chars.next() {
                    None => {
                        return Err(ParseError::new(
                            number,
                            "unexpected end of line in a quoted argument",
                        ));
                    }
                    Some('"') => {
                        if chars.next_if_eq(&'"').is_some() {
                            arg.push('"');
                        } else {
                            break;
                        }
                    }
                    Some('\\') => {
                        arg.push('\\');
                        if let Some(next) = chars.next() {
                            arg.push(next);
                        }
                    }
                    Some(ch) => arg.push(ch),
                }
            }
        } else {
            while let Some(&ch) = chars.peek() {
                if matches!(ch, ' ' | '\t') {
                    break;
                }
                chars.next();
                arg.push(ch);
                if ch == '\\'
                    && let Some(next) = chars.next()
                {
                    arg.push(next);
                }
            }
        }
        args.push(arg);
    }
    Ok(args)
}
