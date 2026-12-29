//! Sed scripts.
use super::{Lexer, TokenKind};

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        match character {
            '#' => lexer.comment(lexer.line_length()),
            '0'..='9' => lexer.take_span(TokenKind::Number, |digit| digit.is_ascii_digit()),
            '$' | '!' => lexer.take(TokenKind::Function, 1),
            '/' => {
                pattern(lexer, '/');
            }
            '\\' if lexer.peek_at(1).is_some_and(|next| !next.is_whitespace()) => {
                let delimiter = lexer.peek_at(1).unwrap_or('/');
                lexer.take(TokenKind::Constant, 1);
                pattern(lexer, delimiter);
            }
            's' | 'y' => {
                lexer.take(TokenKind::Keyword, 1);
                substitution(lexer);
            }
            'a' | 'i' | 'c' => {
                lexer.take(TokenKind::Keyword, 1);
                text(lexer);
            }
            'b' | 't' | 'T' | ':' => {
                if character == ':' && lexer.peek_at(1).is_some_and(|next| !next.is_whitespace()) {
                    let length =
                        lexer.span(|character| !character.is_whitespace() && character != ';');
                    lexer.take(TokenKind::ControlFlow, length);
                } else {
                    lexer.take(
                        if character == ':' {
                            TokenKind::ControlFlow
                        } else {
                            TokenKind::Keyword
                        },
                        1,
                    );
                    spaces(lexer);
                    lexer.take_span(TokenKind::ControlFlow, |character| {
                        !character.is_whitespace() && !matches!(character, ';' | '}')
                    });
                }
            }
            'r' | 'R' | 'w' | 'W' => {
                lexer.take(TokenKind::Keyword, 1);
                spaces(lexer);
                lexer.take(TokenKind::BaseN, lexer.line_length());
            }
            _ if "dDgGhHlnNpPqQxzFve=".contains(character) => lexer.take(TokenKind::Keyword, 1),
            '+' => lexer.take(TokenKind::Error, lexer.line_length()),
            _ if character.is_alphabetic() => lexer.take(TokenKind::Error, lexer.line_length()),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

fn spaces(lexer: &mut Lexer<'_>) {
    lexer.take_span(TokenKind::Normal, |character| {
        matches!(character, ' ' | '\t')
    });
}

/// The text that a command adds: the rest of the line, or lines that each go on
/// with a backslash.
fn text(lexer: &mut Lexer<'_>) {
    if lexer.starts_with("\\") {
        lexer.take(TokenKind::Attribute, 1);
        if lexer.starts_with("\n") {
            lexer.take(TokenKind::Normal, 1);
        }
    } else {
        spaces(lexer);
    }
    loop {
        let length = lexer.line_length();
        let goes_on = lexer.rest()[..length].ends_with('\\');
        lexer.take(TokenKind::Import, length - usize::from(goes_on));
        if !goes_on {
            return;
        }
        lexer.take(TokenKind::Attribute, 1);
        lexer.take(TokenKind::Normal, usize::from(lexer.starts_with("\n")));
    }
}

fn substitution(lexer: &mut Lexer<'_>) {
    let Some(delimiter) = lexer.peek().filter(|delimiter| !delimiter.is_whitespace()) else {
        return;
    };
    let Some(delimiter) = pattern(lexer, delimiter) else {
        return;
    };
    if replacement(lexer, delimiter).is_none() {
        return;
    }
    while let Some(character) = lexer.peek() {
        match character {
            '0'..='9' => lexer.take(TokenKind::Number, 1),
            'g' | 'p' | 'i' | 'I' | 'e' | 'm' | 'M' => lexer.take(TokenKind::Type, 1),
            'w' => {
                lexer.take(TokenKind::Type, 1);
                spaces(lexer);
                return lexer.take(TokenKind::BaseN, lexer.line_length());
            }
            _ => return,
        }
    }
}

/// Take an escape. Pandoc then looks for the escaped character as the one that
/// ends the part.
fn escape(lexer: &mut Lexer<'_>, delimiter: char) -> char {
    let next = lexer.peek_at(1).filter(|next| *next != '\n');
    let Some(next) = next else {
        lexer.take(TokenKind::String, 1);
        return delimiter;
    };
    let kind = if next.is_ascii_digit() || "sSwWbB<>'`".contains(next) && delimiter == '/' {
        TokenKind::SpecialChar
    } else {
        TokenKind::Character
    };
    lexer.take(kind, 1 + next.len_utf8());
    if next.is_ascii_digit() || next == 'd' {
        delimiter
    } else {
        next
    }
}

/// Take a pattern from its delimiter on. Returns the delimiter if it ends.
fn pattern(lexer: &mut Lexer<'_>, delimiter: char) -> Option<char> {
    lexer.take_char(TokenKind::Constant);
    let mut delimiter = delimiter;
    let mut in_set = false;
    while let Some(character) = lexer.peek() {
        if character == '\n' {
            return None;
        } else if character == delimiter {
            lexer.take_char(TokenKind::Constant);
            return Some(delimiter);
        } else if character == '\\' {
            delimiter = escape(lexer, delimiter);
        } else if in_set {
            in_set = character != ']';
            lexer.take_char(if in_set {
                TokenKind::String
            } else {
                TokenKind::SpecialChar
            });
        } else if lexer.starts_with("[^") {
            in_set = true;
            lexer.take(TokenKind::SpecialChar, 2);
        } else {
            in_set = character == '[';
            lexer.take_char(match character {
                '^' | '$' | '.' | '*' | '[' | ']' => TokenKind::SpecialChar,
                '(' | ')' | '+' | '?' | '|' | '{' | '}' => TokenKind::SpecialString,
                _ => TokenKind::String,
            });
        }
    }
    None
}

fn replacement(lexer: &mut Lexer<'_>, delimiter: char) -> Option<char> {
    let mut delimiter = delimiter;
    while let Some(character) = lexer.peek() {
        if character == '\n' {
            return None;
        } else if character == delimiter {
            lexer.take_char(TokenKind::Constant);
            return Some(delimiter);
        } else if character == '\\' {
            delimiter = escape(lexer, delimiter);
        } else {
            lexer.take_char(if character == '&' {
                TokenKind::SpecialChar
            } else {
                TokenKind::String
            });
        }
    }
    None
}
