//! Makefiles.
use super::{Lexer, TokenKind};

const FUNCTIONS: &[&str] = &[
    "abspath",
    "addprefix",
    "addsuffix",
    "and",
    "basename",
    "call",
    "dir",
    "error",
    "eval",
    "file",
    "filter",
    "filter-out",
    "findstring",
    "firstword",
    "flavor",
    "foreach",
    "guile",
    "if",
    "info",
    "intcmp",
    "join",
    "lastword",
    "let",
    "notdir",
    "or",
    "origin",
    "patsubst",
    "realpath",
    "shell",
    "sort",
    "strip",
    "subst",
    "suffix",
    "value",
    "warning",
    "wildcard",
    "word",
    "wordlist",
    "words",
];

fn is_blank(character: char) -> bool {
    matches!(character, ' ' | '\t')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while !lexer.rest().is_empty() {
        line(lexer);
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}

fn line(lexer: &mut Lexer<'_>) {
    if lexer.starts_with("\t") {
        return recipe(lexer);
    }
    lexer.take_span(TokenKind::Normal, is_blank);
    let line = &lexer.rest()[..lexer.line_length()];
    if line.is_empty() {
        return;
    }
    if line.starts_with('#') {
        return comment(lexer);
    }
    let word = line.split(is_blank).next().unwrap_or(line);
    match word {
        "include" | "-include" | "sinclude" | "vpath" => {
            lexer.take(TokenKind::Keyword, word.len());
            return text(lexer, TokenKind::Normal, "");
        }
        "ifeq" | "ifneq" | "ifdef" | "ifndef" | "endif" => {
            lexer.take(TokenKind::ControlFlow, word.len());
            return text(lexer, TokenKind::Normal, "");
        }
        "else" => {
            lexer.take(TokenKind::ControlFlow, word.len());
            return self::line(lexer);
        }
        "define" => return definition(lexer),
        "endef" => return lexer.take(TokenKind::Keyword, word.len()),
        "export" | "unexport" | "undefine" => {
            lexer.take(TokenKind::Keyword, word.len());
            let has_value = lexer.rest()[..lexer.line_length()].contains('=');
            let name =
                lexer.span(|character| !matches!(character, '=' | '#' | '\n' | '?' | ':' | '+'));
            lexer.take(TokenKind::Type, name);
            if has_value {
                assignment(lexer);
            } else {
                text(lexer, TokenKind::Type, "");
            }
            return;
        }
        "override" | "private" => {
            lexer.take(TokenKind::Keyword, word.len());
            lexer.take_span(TokenKind::Normal, is_blank);
            let name =
                lexer.span(|character| !matches!(character, '=' | '#' | '\n' | '?' | ':' | '+'));
            lexer.take(TokenKind::Type, name);
            return assignment(lexer);
        }
        _ => {}
    }
    let Some(mark) = separator(line) else {
        return text(lexer, TokenKind::Normal, "");
    };
    if line[mark..].starts_with(':') && operator_length(&line[mark..]) == 0 {
        return rule(lexer, mark);
    }
    let name = line[..mark].trim_end().len();
    lexer.take(TokenKind::Type, name);
    lexer.take(TokenKind::Normal, mark - name);
    assignment(lexer);
}

/// The length of the assignment operator at the start of `text`, or zero.
fn operator_length(text: &str) -> usize {
    [":::=", "::=", ":=", "?=", "+=", "!=", "="]
        .iter()
        .find(|operator| text.starts_with(**operator))
        .map_or(0, |operator| operator.len())
}

/// The first rule colon or assignment operator outside a variable reference.
fn separator(line: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (index, character) in line.char_indices() {
        match character {
            '(' | '{' => depth += 1,
            ')' | '}' => depth = depth.saturating_sub(1),
            '#' => return None,
            ':' if depth == 0 => return Some(index),
            _ if depth == 0 && operator_length(&line[index..]) > 0 => return Some(index),
            _ => {}
        }
    }
    None
}

fn assignment(lexer: &mut Lexer<'_>) {
    let length = operator_length(lexer.rest());
    lexer.take(TokenKind::Character, length);
    text(lexer, TokenKind::String, "");
}

fn rule(lexer: &mut Lexer<'_>, colon: usize) {
    let line = &lexer.rest()[..lexer.line_length()];
    let colons = line[colon..].len() - line[colon..].trim_start_matches(':').len();
    let target = &line[..colon];
    let is_special = target.starts_with('.')
        && target[1..].starts_with(|character: char| character.is_ascii_alphabetic());
    lexer.take(
        if is_special {
            TokenKind::Other
        } else {
            TokenKind::Number
        },
        colon + colons,
    );
    let line = &lexer.rest()[..lexer.line_length()];
    if let Some(mark) = separator(line).filter(|mark| operator_length(&line[*mark..]) > 0) {
        let name = line[..mark].trim_end().len();
        let start = line.len() - line.trim_start_matches(is_blank).len();
        let word = line[start..].split(is_blank).next().unwrap_or(line);
        if matches!(word, "export" | "override" | "private") {
            lexer.take(TokenKind::Type, start);
            lexer.take(TokenKind::Keyword, word.len());
            lexer.take(TokenKind::Type, mark - start - word.len());
        } else {
            lexer.take(TokenKind::Type, name);
            lexer.take(TokenKind::Normal, mark - name);
        }
        return assignment(lexer);
    }
    text(lexer, TokenKind::Type, ";");
    if lexer.starts_with(";") {
        lexer.take(TokenKind::Character, 1);
        text(lexer, TokenKind::Normal, "");
    }
}

fn definition(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::Keyword, "define".len());
    lexer.take_span(TokenKind::Normal, is_blank);
    lexer.take(TokenKind::Type, lexer.line_length());
    while !lexer.rest().is_empty() {
        lexer.take(TokenKind::Normal, 1);
        if lexer
            .rest()
            .trim_start_matches([' ', '\t'])
            .starts_with("endef")
        {
            lexer.take_span(TokenKind::Normal, is_blank);
            lexer.take(TokenKind::Keyword, "endef".len());
            return;
        }
        text(lexer, TokenKind::String, "");
        if lexer.peek().is_some_and(|character| character != '\n') {
            lexer.take_char(TokenKind::String);
        }
    }
}

fn recipe(lexer: &mut Lexer<'_>) {
    lexer.take_span(TokenKind::Normal, is_blank);
    let kind = if matches!(lexer.peek(), Some('@' | '-')) {
        lexer.take(TokenKind::Character, 1);
        TokenKind::Function
    } else {
        TokenKind::Normal
    };
    if kind == TokenKind::Function && lexer.starts_with("#") {
        return comment(lexer);
    }
    let mut quote = None;
    while let Some(character) = lexer.peek() {
        let kind = quote.map_or(kind, |_| TokenKind::String);
        match character {
            '\n' => return,
            '\\' if matches!(lexer.peek_at(1), Some('\n') | None) => {
                lexer.take(TokenKind::Character, 1);
                lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
            }
            '"' | '\'' => {
                lexer.take(TokenKind::String, 1);
                if quote.is_none() {
                    quote = Some(character);
                } else if quote == Some(character) {
                    quote = None;
                }
            }
            '#' if quote.is_none() && lexer.previous().is_some_and(char::is_whitespace) => {
                return comment(lexer);
            }
            '$' => variable(lexer),
            _ => lexer.take_char(kind),
        }
    }
}

fn comment(lexer: &mut Lexer<'_>) {
    lexer.comment(lexer.line_length());
}

/// Text with variable references, up to the end of the line or one of `stops`.
fn text(lexer: &mut Lexer<'_>, kind: TokenKind, stops: &str) {
    let in_string = stops.starts_with(['"', '\'']);
    while let Some(character) = lexer.peek() {
        match character {
            '\n' => return,
            _ if stops.contains(character) => return,
            '$' => variable(lexer),
            '#' if !in_string && !lexer.source[..lexer.position].ends_with('\\') => {
                return comment(lexer);
            }
            '\\' if kind == TokenKind::String && !in_string && lexer.peek_at(1) == Some('\n') => {
                lexer.take(TokenKind::Character, 1);
                lexer.take(TokenKind::Normal, 1);
            }
            _ => lexer.take_char(kind),
        }
    }
}

/// A reference such as `$@`, `$(NAME)` or `$(function arguments)`, with the ones
/// nested in it.
fn variable(lexer: &mut Lexer<'_>) {
    let close = match lexer.peek_at(1) {
        Some('(') => ')',
        Some('{') => '}',
        next => {
            let length = next.filter(|next| *next != '\n').map_or(0, char::len_utf8);
            return lexer.take(TokenKind::Character, 1 + length);
        }
    };
    // The closing brackets still expected, each with the kind of the text inside.
    let mut open: Vec<(char, TokenKind)> = Vec::new();
    open.push((close, begin_reference(lexer)));
    while let Some(&(close, kind)) = open.last() {
        let Some(character) = lexer.peek() else {
            return;
        };
        match character {
            '\n' if !lexer.source[..lexer.position].ends_with('\\') => return,
            _ if character == close => {
                open.pop();
                lexer.take(TokenKind::Character, 1);
            }
            '$' => match lexer.peek_at(1) {
                Some('(') => open.push((')', begin_reference(lexer))),
                Some('{') => open.push(('}', begin_reference(lexer))),
                next => {
                    let length = next.map_or(0, char::len_utf8);
                    lexer.take(TokenKind::Character, 1 + length);
                }
            },
            ',' if kind == TokenKind::String => lexer.take(TokenKind::Keyword, 1),
            ':' | '=' if kind != TokenKind::String => {
                if let Some(last) = open.last_mut() {
                    last.1 = TokenKind::SpecialString;
                }
                lexer.take(TokenKind::Keyword, 1);
            }
            _ => lexer.take_char(kind),
        }
    }
}

/// Take the opening of a reference and a function name, and return the kind of
/// the text that follows.
fn begin_reference(lexer: &mut Lexer<'_>) -> TokenKind {
    lexer.take(TokenKind::Character, 2);
    let length = lexer.span(|character| character.is_ascii_lowercase() || character == '-');
    let word = &lexer.rest()[..length];
    if FUNCTIONS.contains(&word) && lexer.rest()[length..].starts_with(is_blank) {
        lexer.take(TokenKind::Keyword, length);
        TokenKind::String
    } else {
        TokenKind::Type
    }
}
