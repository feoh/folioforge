//! Rust.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (
        TokenKind::BuiltIn,
        &[
            "Add",
            "Any",
            "AsMut",
            "AsRef",
            "Binary",
            "BitAnd",
            "BitOr",
            "BitXor",
            "Borrow",
            "BufRead",
            "Clone",
            "Copy",
            "Debug",
            "Decodable",
            "Default",
            "Deref",
            "DerefMut",
            "Display",
            "Div",
            "DoubleEndedIterator",
            "Drop",
            "Encodable",
            "Eq",
            "Error",
            "ExactSizeIterator",
            "Extend",
            "Fn",
            "FnMut",
            "FnOnce",
            "From",
            "FromIterator",
            "FromStr",
            "Future",
            "Hash",
            "Hasher",
            "Index",
            "IndexMut",
            "Into",
            "IntoIterator",
            "Iterator",
            "LowerExp",
            "LowerHex",
            "Mul",
            "Neg",
            "Not",
            "Octal",
            "Ord",
            "PartialEq",
            "PartialOrd",
            "Pointer",
            "Rand",
            "Read",
            "Rem",
            "Seek",
            "Send",
            "Shl",
            "Shr",
            "Sized",
            "Str",
            "Sub",
            "Sync",
            "ToOwned",
            "ToString",
            "TryFrom",
            "TryInto",
            "Unpin",
            "UpperHex",
            "Write",
        ],
    ),
    (
        TokenKind::ControlFlow,
        &[
            "break", "continue", "else", "for", "if", "loop", "match", "return", "while",
        ],
    ),
    (
        TokenKind::Constant,
        &[
            "Cons",
            "EOF",
            "EXIT_FAILURE",
            "EXIT_SUCCESS",
            "Err",
            "Failure",
            "Nil",
            "None",
            "Ok",
            "RAND_MAX",
            "SEEK_CUR",
            "SEEK_END",
            "SEEK_SET",
            "Some",
            "Success",
            "false",
            "true",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "Box",
            "FILE",
            "Option",
            "Path",
            "PathBuf",
            "Result",
            "Self",
            "String",
            "Vec",
            "bool",
            "c_char",
            "c_double",
            "c_float",
            "c_int",
            "c_long",
            "c_longlong",
            "c_schar",
            "c_short",
            "c_uchar",
            "c_uint",
            "c_ulong",
            "c_ulonglong",
            "c_ushort",
            "c_void",
            "char",
            "f32",
            "f64",
            "i128",
            "i16",
            "i32",
            "i64",
            "i8",
            "isize",
            "ptrdiff_t",
            "size_t",
            "str",
            "u128",
            "u16",
            "u32",
            "u64",
            "u8",
            "usize",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "abstract", "as", "async", "await", "become", "box", "const", "crate", "default", "do",
            "dyn", "enum", "extern", "final", "fn", "impl", "in", "let", "macro", "mod", "move",
            "mut", "override", "priv", "proc", "pub", "pure", "ref", "self", "static", "struct",
            "super", "trait", "try", "type", "typeof", "union", "unsafe", "unsized", "use",
            "virtual", "where", "yield",
        ],
    ),
];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    // Open brackets inside an attribute, if the position is in one.
    let mut attribute: Option<usize> = None;
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("//") {
            lexer.comment(lexer.line_length());
        } else if lexer.starts_with("/*") {
            lexer.comment(block_comment(lexer.rest()));
        } else if lexer.starts_with("#[") || lexer.starts_with("#![") {
            let length = lexer.span(|character| character != '[') + 1;
            lexer.take(TokenKind::Attribute, length);
            attribute = Some(1);
        } else if let Some(depth) = attribute.filter(|_| "()[]".contains(character)) {
            lexer.take(TokenKind::Attribute, 1);
            attribute = match character {
                '(' | '[' => Some(depth + 1),
                _ => Some(depth - 1).filter(|depth| *depth > 0),
            };
        } else if quoted(lexer) {
        } else if character == '\'' {
            lifetime(lexer);
        } else if character.is_ascii_digit() {
            number(lexer);
        } else if lexer.starts_with("::") {
            lexer.take(TokenKind::Preprocessor, 2);
        } else if character.is_alphabetic() || character == '_' {
            word(lexer);
        } else if "+-*/%=<>!&|^?:;,.{}@$".contains(character) {
            lexer.take(TokenKind::Operator, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn block_comment(rest: &str) -> usize {
    let mut depth = 0usize;
    let mut index = 0;
    while let Some(found) = rest[index..].find(['/', '*']) {
        index += found;
        let mark = &rest[index..];
        if mark.starts_with("/*") {
            depth += 1;
            index += 2;
        } else if mark.starts_with("*/") {
            depth -= 1;
            index += 2;
            if depth == 0 {
                return index;
            }
        } else {
            index += 1;
        }
    }
    rest.len()
}

fn word(lexer: &mut Lexer<'_>) {
    let word = lexer.word();
    let rest = &lexer.rest()[word.len()..];
    if rest.starts_with("::") {
        return lexer.take(TokenKind::Preprocessor, word.len() + 2);
    }
    if rest.starts_with('!') && !rest.starts_with("!=") {
        return lexer.take(TokenKind::Preprocessor, word.len() + 1);
    }
    lexer.take(
        word_kind(WORDS, word).unwrap_or(TokenKind::Normal),
        word.len(),
    );
    if word == "fn" {
        // A function's name is plain even where it is also a known name.
        lexer.take_span(TokenKind::Normal, |character| character == ' ');
        lexer.take_span(TokenKind::Normal, is_word_character);
    }
}

/// Take a string or character literal, if one starts here.
fn quoted(lexer: &mut Lexer<'_>) -> bool {
    let rest = lexer.rest();
    let plain = rest.strip_prefix('b').unwrap_or(rest);
    let prefix = rest.len() - plain.len();
    if let Some(raw) = plain.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        if raw[hashes..].starts_with('"') {
            let close = format!("\"{}", "#".repeat(hashes));
            let length = lexer.length_through(prefix + 2 + hashes, &close);
            lexer.take(TokenKind::String, length);
            return true;
        }
    }
    if plain.starts_with('"') {
        lexer.take(TokenKind::String, prefix + 1);
        while let Some(character) = lexer.peek() {
            match character {
                '"' => {
                    lexer.take(TokenKind::String, 1);
                    return true;
                }
                '\\' => escape(lexer),
                '\n' => lexer.take(TokenKind::Normal, 1),
                _ => lexer.take_span(TokenKind::String, |character| {
                    !matches!(character, '"' | '\\' | '\n')
                }),
            }
        }
        return true;
    }
    let Some(content) = plain.strip_prefix('\'') else {
        return false;
    };
    let mut characters = content.chars();
    match characters.next() {
        Some('\\') => {
            lexer.take(TokenKind::Character, prefix + 1);
            escape(lexer);
            let closes = lexer.starts_with("'");
            lexer.take(TokenKind::Character, usize::from(closes));
            true
        }
        Some(character) if characters.next() == Some('\'') => {
            lexer.take(TokenKind::Character, prefix + 2 + character.len_utf8());
            true
        }
        _ => false,
    }
}

fn escape(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let length = match rest.as_bytes().get(1) {
        Some(b'n' | b'r' | b't' | b'0' | b'\\' | b'\'' | b'"') => 2,
        Some(b'x') => {
            2 + rest
                .bytes()
                .skip(2)
                .take(2)
                .take_while(u8::is_ascii_hexdigit)
                .count()
        }
        Some(b'u') if rest[2..].starts_with('{') => rest
            .find('}')
            .filter(|index| *index < 12)
            .map_or(1, |index| index + 1),
        Some(b'\n') | None => return lexer.take(TokenKind::SpecialChar, 1),
        Some(_) => 0,
    };
    if length > 0 {
        return lexer.take(TokenKind::SpecialChar, length);
    }
    lexer.take(TokenKind::SpecialChar, 1);
    lexer.take_char(TokenKind::Error);
}

fn lifetime(lexer: &mut Lexer<'_>) {
    let name = lexer.rest()[1..]
        .find(|character| !is_word_character(character))
        .unwrap_or(lexer.rest().len() - 1);
    lexer.take(TokenKind::Other, 1 + name);
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let mut end = rest
        .find(|character| !is_word_character(character))
        .unwrap_or(rest.len());
    let is_decimal = !rest.starts_with("0x") && !rest.starts_with("0b") && !rest.starts_with("0o");
    let extend = |end: usize| {
        end + rest[end..]
            .find(|character| !is_word_character(character))
            .unwrap_or(rest.len() - end)
    };
    let digit_at = |index: usize| rest.as_bytes().get(index).is_some_and(u8::is_ascii_digit);
    if is_decimal && rest[end..].starts_with('.') && digit_at(end + 1) {
        end = extend(end + 1);
    }
    if is_decimal
        && rest[..end].ends_with(['e', 'E'])
        && rest[end..].starts_with(['+', '-'])
        && digit_at(end + 1)
    {
        end = extend(end + 1);
    }
    lexer.take(TokenKind::Number, end);
}
