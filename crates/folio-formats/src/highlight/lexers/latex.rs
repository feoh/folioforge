//! LaTeX.
use super::super::reference_language;
use super::{Lexer, TokenKind};

/// Commands whose first argument is a name.
const NAMING: &[&str] = &[
    "Cref",
    "autocite",
    "autoref",
    "begin",
    "cite",
    "citep",
    "citet",
    "cref",
    "end",
    "eqref",
    "footcite",
    "label",
    "nocite",
    "pageref",
    "parencite",
    "ref",
    "textcite",
    "vref",
];
const SECTIONS: &[&str] = &[
    "chapter",
    "paragraph",
    "part",
    "section",
    "subparagraph",
    "subsection",
    "subsubsection",
];
const FILES: &[&str] = &[
    "bibliography",
    "bibliographystyle",
    "documentclass",
    "include",
    "includegraphics",
    "usepackage",
];
const DEFINITIONS: &[&str] = &["newcommand", "providecommand", "renewcommand"];
const MATHEMATICS: &[&str] = &[
    "align",
    "alignat",
    "displaymath",
    "dmath",
    "eqnarray",
    "equation",
    "flalign",
    "gather",
    "math",
    "multline",
];
const VERBATIM: &[&str] = &["Verbatim", "lstlisting", "minted", "verbatim"];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut tables = 0usize;
    while let Some(character) = lexer.peek() {
        match character {
            '%' => lexer.comment(lexer.line_length()),
            '$' => {
                let mark = if lexer.starts_with("$$") { "$$" } else { "$" };
                lexer.take(TokenKind::SpecialString, mark.len());
                mathematics(lexer, mark);
            }
            '&' if tables > 0 => lexer.take(TokenKind::Operator, 1),
            '\\' => command(lexer, &mut tables),
            _ => lexer.take_span(TokenKind::Normal, |character| {
                !matches!(character, '%' | '$' | '\\') && (tables == 0 || character != '&')
            }),
        }
    }
}

fn command_length(text: &str) -> usize {
    let name = text[1..]
        .find(|character: char| !character.is_ascii_alphabetic() && character != '@')
        .unwrap_or(text.len() - 1);
    if name > 0 {
        1 + name
    } else {
        1 + text[1..].chars().next().map_or(0, char::len_utf8)
    }
}

fn command(lexer: &mut Lexer<'_>, tables: &mut usize) {
    for (open, close) in [("\\(", "\\)"), ("\\[", "\\]")] {
        if lexer.starts_with(open) {
            lexer.take(TokenKind::SpecialString, open.len());
            return mathematics(lexer, close);
        }
    }
    let length = command_length(lexer.rest());
    let name = &lexer.rest()[1..length];
    if name == "begin" || name == "end" {
        return environment(lexer, length, tables);
    }
    let kind = if NAMING.contains(&name) || SECTIONS.contains(&name) {
        TokenKind::Keyword
    } else if FILES.contains(&name) {
        TokenKind::BuiltIn
    } else {
        TokenKind::Function
    };
    let is_starred = lexer.rest()[length..].starts_with('*');
    if is_starred && (NAMING.contains(&name) || FILES.contains(&name)) {
        return lexer.take(TokenKind::Function, length);
    }
    let takes_star = SECTIONS.contains(&name) || DEFINITIONS.contains(&name);
    lexer.take(kind, length + usize::from(is_starred && takes_star));
    if name == "verb" {
        if let Some(mark) = lexer.peek().filter(|mark| !mark.is_whitespace()) {
            let line = lexer.nearby_line();
            let end = line[mark.len_utf8()..]
                .find(mark)
                .map_or(line.len(), |index| index + 2 * mark.len_utf8());
            lexer.take(TokenKind::Normal, end);
        }
    } else if NAMING.contains(&name) || FILES.contains(&name) || DEFINITIONS.contains(&name) {
        named_argument(lexer);
    }
}

fn named_argument(lexer: &mut Lexer<'_>) {
    while lexer.starts_with("[") {
        let line = lexer.nearby_line();
        let Some(end) = line.find(']') else {
            return;
        };
        let end = lexer.position + end + 1;
        while lexer.position < end {
            if lexer.starts_with("\\") {
                let length = command_length(lexer.rest());
                lexer.take(TokenKind::Function, length);
            } else {
                lexer.take_char(TokenKind::Normal);
            }
        }
    }
    if lexer.starts_with("{") {
        lexer.take(TokenKind::Normal, 1);
        lexer.take_span(TokenKind::Extension, |character| {
            !matches!(character, '}' | '{' | '\n')
        });
    }
}

fn environment(lexer: &mut Lexer<'_>, length: usize, tables: &mut usize) {
    let begins = lexer.starts_with("\\begin");
    let name = lexer.rest()[length..].strip_prefix('{').and_then(|rest| {
        let end = rest.find(['}', '\n', '{', '\\'])?;
        rest[end..].starts_with('}').then(|| rest[..end].to_owned())
    });
    lexer.take(TokenKind::Keyword, length);
    let Some(name) = name else {
        return;
    };
    let base = name.trim_end_matches('*');
    lexer.take(TokenKind::Normal, 1);
    lexer.take(TokenKind::Extension, name.len());
    lexer.take(TokenKind::Normal, 1);
    let is_table = matches!(base, "tabular" | "tabularx" | "longtable" | "supertabular");
    if is_table {
        *tables = if begins {
            *tables + 1
        } else {
            tables.saturating_sub(1)
        };
    }
    if !begins {
        return;
    }
    let close = format!("\\end{{{name}}}");
    if MATHEMATICS.contains(&base) {
        mathematics(lexer, &close);
    } else if VERBATIM.contains(&base) {
        let end = lexer.position + lexer.rest().find(&close).unwrap_or(lexer.rest().len());
        if base == "minted" && lexer.starts_with("{") {
            return minted(lexer, end);
        }
        while lexer.position < end {
            let kind = if lexer.peek() == Some('\n') {
                TokenKind::Normal
            } else {
                TokenKind::VerbatimString
            };
            lexer.take_char(kind);
        }
    }
}

/// Code in the language that `\begin{minted}` names.
fn minted(lexer: &mut Lexer<'_>, end: usize) {
    let argument = lexer.length_through(1, "}").min(end - lexer.position);
    let language = lexer.rest()[1..argument].trim_end_matches('}').to_owned();
    lexer.take(TokenKind::Normal, argument);
    let code = &lexer.source[lexer.position..end];
    let tokens = reference_language(&language)
        .filter(|name| *name != "latex")
        .and_then(|name| super::tokenize(name, code));
    match tokens {
        Some(tokens) => {
            for token in tokens {
                lexer.take(token.kind, token.text.len());
            }
        }
        None => lexer.take(TokenKind::VerbatimString, code.len()),
    }
}

/// Mathematics up to `close`, which is a delimiter or the end of an environment.
fn mathematics(lexer: &mut Lexer<'_>, close: &str) {
    let is_environment = close.starts_with("\\end");
    // Braces open inside `\text{...}`, whose contents are not mathematics.
    let mut text_depth = 0usize;
    while let Some(character) = lexer.peek() {
        if text_depth == 0 && lexer.starts_with(close) {
            if !is_environment {
                lexer.take(TokenKind::SpecialString, close.len());
            }
            return;
        }
        match character {
            '%' => lexer.comment(lexer.line_length()),
            '\\' => {
                let length = command_length(lexer.rest());
                let introduces_text =
                    matches!(&lexer.rest()[1..length], "text" | "intertext" | "mbox")
                        && lexer.rest()[length..].starts_with('{');
                lexer.take(TokenKind::SpecialChar, length);
                if introduces_text {
                    lexer.take(TokenKind::Normal, 1);
                    text_depth = 1;
                }
            }
            '{' | '}' if text_depth > 0 => {
                text_depth = if character == '{' {
                    text_depth + 1
                } else {
                    text_depth - 1
                };
                lexer.take(TokenKind::Normal, 1);
            }
            '$' if text_depth > 0 => {
                let line = lexer.nearby_line();
                let length = line[1..].find('$').map_or(1, |index| index + 2);
                lexer.take(TokenKind::SpecialString, length);
            }
            _ if text_depth > 0 => lexer.take_char(TokenKind::Normal),
            '\n' => lexer.take(TokenKind::Normal, 1),
            _ => lexer.take_char(TokenKind::SpecialString),
        }
    }
}
