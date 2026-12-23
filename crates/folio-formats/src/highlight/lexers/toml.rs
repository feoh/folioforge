//! TOML.
use super::{Lexer, TokenKind, is_word_character};

fn is_key_character(character: char) -> bool {
    is_word_character(character) || matches!(character, '-' | '.')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        match character {
            '#' => lexer.comment(lexer.line_length()),
            '[' => table_name(lexer),
            _ if character.is_whitespace() => {
                lexer.take_span(TokenKind::Normal, char::is_whitespace);
            }
            _ if is_key_character(character) || matches!(character, '"' | '\'') => {
                key(lexer);
                lexer.take_span(TokenKind::Normal, |character| {
                    matches!(character, ' ' | '\t')
                });
                if lexer.starts_with("=") {
                    lexer.take(TokenKind::Operator, 1);
                    value(lexer);
                }
            }
            _ => lexer.take_char(TokenKind::Error),
        }
    }
}

fn table_name(lexer: &mut Lexer<'_>) {
    let mut depth = 0i32;
    while let Some(character) = lexer.peek() {
        match character {
            '\n' => return,
            '"' => {
                lexer.take(TokenKind::Keyword, 1);
                lexer.take_span(TokenKind::Type, |character| {
                    !matches!(character, '"' | '\n')
                });
                let closes = lexer.starts_with("\"");
                lexer.take(TokenKind::Type, usize::from(closes));
            }
            _ => {
                depth += i32::from(character == '[') - i32::from(character == ']');
                lexer.take_char(TokenKind::Keyword);
                if depth == 0 {
                    return;
                }
            }
        }
    }
}

fn key(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        let length = match character {
            '"' | '\'' => lexer.rest()[1..]
                .find([character, '\n'])
                .map_or(lexer.rest().len(), |index| index + 2),
            _ => lexer.span(is_key_character),
        };
        if length == 0 {
            return;
        }
        lexer.take(TokenKind::Type, length);
    }
}

/// A value and the arrays and tables inside it.
fn value(lexer: &mut Lexer<'_>) {
    // For each open bracket, whether it is a table.
    let mut open: Vec<bool> = Vec::new();
    while let Some(character) = lexer.peek() {
        let in_table = open.last() == Some(&true);
        match character {
            '\n' if open.is_empty() => return,
            '#' => lexer.comment(lexer.line_length()),
            '[' | '{' => {
                open.push(character == '{');
                lexer.take(TokenKind::Operator, 1);
            }
            ']' | '}' => {
                open.pop();
                lexer.take(TokenKind::Operator, 1);
            }
            ',' => lexer.take(TokenKind::Operator, 1),
            '=' => {
                lexer.take(TokenKind::Operator, 1);
                // Leave the brackets as they are: a value follows.
                lexer.take_span(TokenKind::Normal, |character| character == ' ');
                if !matches!(lexer.peek(), Some('[' | '{')) {
                    scalar(lexer);
                }
            }
            _ if character.is_whitespace() => {
                let kind = if in_table && character != '\n' {
                    TokenKind::Operator
                } else {
                    TokenKind::Normal
                };
                lexer.take(kind, 1);
            }
            _ if in_table => {
                let start = lexer.position;
                key(lexer);
                if lexer.position == start {
                    lexer.take_char(TokenKind::Error);
                }
            }
            _ => scalar(lexer),
        }
    }
}

fn scalar(lexer: &mut Lexer<'_>) {
    for quote in ["\"\"\"", "'''", "\"", "'"] {
        if lexer.starts_with(quote) {
            return string(lexer, quote);
        }
    }
    let length =
        lexer.span(|character| is_key_character(character) || matches!(character, '+' | ':'));
    if length == 0 {
        return lexer.take_char(TokenKind::Normal);
    }
    let rest = lexer.rest();
    let bytes = rest.as_bytes();
    let is_date = length >= 8
        && bytes[0].is_ascii_digit()
        && (bytes[2] == b':' || (bytes[4] == b'-' && bytes[7] == b'-'));
    if is_date {
        // A space may separate a date from its time.
        let time = rest[length..].strip_prefix(' ').map_or(0, |time| {
            let is_time = time.len() >= 8 && time.as_bytes()[2] == b':';
            let end = time
                .find(|character: char| {
                    !is_key_character(character) && !matches!(character, ':' | '+')
                })
                .unwrap_or(time.len());
            if is_time { end + 1 } else { 0 }
        });
        return lexer.take(TokenKind::BaseN, length + time);
    }
    let text = &rest[..length];
    let unsigned = text.trim_start_matches(['+', '-']);
    let is_prefixed = ["0x", "0o", "0b"]
        .iter()
        .any(|prefix| unsigned.starts_with(prefix));
    let kind = if matches!(text, "true" | "false") {
        TokenKind::Constant
    } else if matches!(unsigned, "inf" | "nan") {
        TokenKind::Float
    } else if !unsigned.starts_with(|character: char| character.is_ascii_digit()) {
        TokenKind::Type
    } else if !is_prefixed && unsigned.contains(['.', 'e', 'E']) {
        TokenKind::Float
    } else {
        TokenKind::Number
    };
    lexer.take(kind, length);
}

fn string(lexer: &mut Lexer<'_>, quote: &str) {
    let text_kind = if quote.starts_with('\'') {
        TokenKind::VerbatimString
    } else {
        TokenKind::String
    };
    lexer.take(TokenKind::String, quote.len());
    while let Some(character) = lexer.peek() {
        if lexer.starts_with(quote) {
            return lexer.take(TokenKind::String, quote.len());
        }
        match character {
            '\n' if quote.len() == 1 => return,
            '\n' => lexer.take(TokenKind::Normal, 1),
            '\\' if text_kind == TokenKind::String => {
                let (kind, length) = match lexer.peek_at(1) {
                    Some('b' | 't' | 'n' | 'f' | 'r' | 'e' | '"' | '\\') => {
                        (TokenKind::SpecialChar, 2)
                    }
                    Some('u') => (TokenKind::SpecialChar, escape_length(lexer.rest(), 6)),
                    Some('U') => (TokenKind::SpecialChar, escape_length(lexer.rest(), 10)),
                    Some('\n') | None => (TokenKind::SpecialChar, 1),
                    Some(other) => (TokenKind::Error, 1 + other.len_utf8()),
                };
                lexer.take(kind, length);
            }
            _ => lexer.take_char(text_kind),
        }
    }
}

fn escape_length(text: &str, limit: usize) -> usize {
    2 + text
        .bytes()
        .take(limit)
        .skip(2)
        .take_while(u8::is_ascii_hexdigit)
        .count()
}
