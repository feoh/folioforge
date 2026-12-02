//! Line lexer for mdoc source: splits input into text, blank and macro
//! lines and macro lines into arguments, the way Pandoc 3.14's mdoc reader
//! tokenizes them (delimiters and callable macro names are recognised
//! whether or not the argument is quoted; `\&` defeats both).
use super::ParseError;
use super::escape::unescape;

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

/// Remove a `\"` comment, skipping over other escapes.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            if bytes.get(index + 1) == Some(&b'"') {
                return &line[..index];
            }
            index += 2;
        } else {
            index += 1;
        }
    }
    line
}

pub(super) fn lex(source: &str) -> Result<Vec<Line>, ParseError> {
    let mut lines = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let number = index + 1;
        if let Some(control) = raw.strip_prefix('.') {
            let control = strip_comment(control);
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
            lines.push(Line::Macro(MacroLine {
                name: name.to_owned(),
                args,
                number,
            }));
        } else {
            let text = strip_comment(raw);
            if raw.trim().is_empty() {
                lines.push(Line::Blank);
            } else if text.trim().is_empty() {
                lines.push(Line::Empty);
            } else {
                lines.push(Line::Text(text.to_owned()));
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
