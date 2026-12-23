use super::{Lexer, TokenKind};

pub(super) fn run(lexer: &mut Lexer<'_>) {
    // For each open bracket, whether it is an object.
    let mut open: Vec<bool> = Vec::new();
    let mut in_value = false;
    while let Some(character) = lexer.peek() {
        let is_object = open.last().copied().unwrap_or(false);
        let bracket = |is_object| {
            if is_object {
                TokenKind::Function
            } else {
                TokenKind::Other
            }
        };
        match character {
            '{' | '[' => {
                open.push(character == '{');
                in_value = false;
                lexer.take_char(bracket(character == '{'));
            }
            '}' | ']' => {
                lexer.take_char(bracket(character == '}'));
                open.pop();
                in_value = open.last().copied().unwrap_or(false);
            }
            ',' => {
                in_value = false;
                lexer.take_char(bracket(is_object));
            }
            ':' => {
                in_value = true;
                lexer.take_char(TokenKind::Function);
            }
            '"' => string(lexer, is_object && !in_value),
            '-' | '0'..='9' => {
                let length = lexer.span(|character| {
                    character.is_ascii_digit() || matches!(character, '-' | '+' | '.' | 'e' | 'E')
                });
                let is_float = lexer.rest()[..length].contains(['.', 'e', 'E']);
                lexer.take(
                    if is_float {
                        TokenKind::Float
                    } else {
                        TokenKind::Number
                    },
                    length,
                );
            }
            _ => {
                let word = lexer.word();
                match word {
                    "true" | "false" | "null" => lexer.take(TokenKind::Keyword, word.len()),
                    "" => lexer.take_char(TokenKind::Normal),
                    _ => lexer.take(TokenKind::Error, word.len()),
                }
            }
        }
    }
}

fn string(lexer: &mut Lexer<'_>, is_key: bool) {
    let kind = if is_key {
        TokenKind::Type
    } else {
        TokenKind::String
    };
    lexer.take(kind, 1);
    loop {
        let plain = lexer.span(|character| !matches!(character, '"' | '\\' | '\n'));
        lexer.take(kind, plain);
        match lexer.peek() {
            Some('"') => return lexer.take(kind, 1),
            Some('\\') => {
                let escape = lexer.rest();
                let length = if let Some(digits) = escape.strip_prefix("\\u") {
                    2 + digits
                        .bytes()
                        .take(4)
                        .take_while(u8::is_ascii_hexdigit)
                        .count()
                } else {
                    1 + escape[1..].chars().next().map_or(0, char::len_utf8)
                };
                lexer.take(TokenKind::Character, length);
            }
            _ => return,
        }
    }
}
