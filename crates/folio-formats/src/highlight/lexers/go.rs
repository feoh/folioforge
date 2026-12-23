//! Go.
use super::{Lexer, TokenKind, Words, word_kind};

const WORDS: Words = &[
    (
        TokenKind::BuiltIn,
        &[
            "append", "cap", "close", "complex", "copy", "delete", "imag", "len", "make", "new",
            "panic", "print", "println", "real", "recover",
        ],
    ),
    (
        TokenKind::ControlFlow,
        &[
            "break",
            "case",
            "continue",
            "default",
            "defer",
            "else",
            "fallthrough",
            "for",
            "go",
            "goto",
            "if",
            "return",
            "select",
            "switch",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "any",
            "bool",
            "byte",
            "comparable",
            "complex128",
            "complex64",
            "error",
            "float32",
            "float64",
            "int",
            "int16",
            "int32",
            "int64",
            "int8",
            "rune",
            "string",
            "uint",
            "uint16",
            "uint32",
            "uint64",
            "uint8",
            "uintptr",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "chan",
            "const",
            "func",
            "import",
            "interface",
            "map",
            "package",
            "range",
            "struct",
            "type",
            "var",
        ],
    ),
    (TokenKind::Other, &["false", "iota", "nil", "true"]),
];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("//") {
            lexer.comment(lexer.line_length());
        } else if lexer.starts_with("/*") {
            lexer.comment(lexer.length_through(2, "*/"));
        } else if character == '`' {
            lexer.take(TokenKind::String, lexer.length_through(1, "`"));
        } else if character == '"' {
            string(lexer);
        } else if character == '\'' {
            let line = &lexer.rest()[..lexer.line_length()];
            let mut escaped = true;
            let close = line.find(|character| {
                let ends = character == '\'' && !escaped;
                escaped = character == '\\' && !escaped;
                ends
            });
            lexer.take(
                TokenKind::Character,
                close.map_or(line.len(), |index| index + 1),
            );
        } else if character.is_ascii_digit()
            || (character == '.' && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()))
        {
            number(lexer);
        } else if character.is_alphabetic() || character == '_' {
            let word = lexer.word();
            lexer.take(
                word_kind(WORDS, word).unwrap_or(TokenKind::Normal),
                word.len(),
            );
        } else if "+-*/%=<>!&|^~?:;,.()[]{}".contains(character) {
            lexer.take(TokenKind::Operator, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn string(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '"' => return lexer.take(TokenKind::String, 1),
            '\n' => return,
            '\\' => {
                let rest = lexer.rest();
                let digits = |limit: usize, start: usize, radix: u32| {
                    rest.chars()
                        .skip(start)
                        .take(limit)
                        .take_while(|character| character.is_digit(radix))
                        .count()
                };
                let length = match rest.as_bytes().get(1) {
                    Some(b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' | b'\\' | b'"' | b'\'') => {
                        2
                    }
                    Some(b'x') if digits(2, 2, 16) == 2 => 4,
                    Some(b'u') if digits(4, 2, 16) == 4 => 6,
                    Some(b'U') if digits(8, 2, 16) == 8 => 10,
                    Some(b'0'..=b'7') if digits(3, 1, 8) == 3 => 4,
                    _ => 0,
                };
                if length == 0 {
                    lexer.take(TokenKind::Error, 1);
                } else {
                    lexer.take(TokenKind::Character, length);
                }
            }
            _ => lexer.take_span(TokenKind::String, |character| {
                !matches!(character, '"' | '\n' | '\\')
            }),
        }
    }
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let prefix = rest.as_bytes().get(1).map(u8::to_ascii_lowercase);
    let radix = match prefix {
        Some(b'x') if rest.starts_with('0') => 16,
        Some(b'b') if rest.starts_with('0') => 2,
        Some(b'o') if rest.starts_with('0') => 8,
        _ => 10,
    };
    let start = if radix == 10 { 0 } else { 2 };
    let mut previous = ' ';
    let mut is_float = false;
    let length = rest[start..]
        .find(|character: char| {
            let is_exponent = match radix {
                16 => matches!(character, 'p' | 'P'),
                10 => matches!(character, 'e' | 'E'),
                _ => false,
            };
            let is_sign = matches!(character, '+' | '-')
                && matches!(previous, 'e' | 'E' | 'p' | 'P')
                && is_float;
            is_float |= is_exponent || character == '.';
            previous = character;
            !(character.is_digit(radix) || is_exponent || is_sign || matches!(character, '.' | '_'))
        })
        .map_or(rest.len(), |length| start + length);
    if is_float {
        lexer.take(TokenKind::Float, length);
    } else if radix == 10 && length > 1 && rest.starts_with('0') {
        let octal = rest[..length].find(['8', '9']).unwrap_or(length);
        lexer.take(TokenKind::BaseN, octal);
        lexer.take(TokenKind::Error, length - octal);
    } else if radix == 10 {
        lexer.take(TokenKind::Number, length);
    } else {
        lexer.take(TokenKind::BaseN, length);
    }
    if lexer.word() == "i" {
        lexer.take(TokenKind::BuiltIn, 1);
    }
}
