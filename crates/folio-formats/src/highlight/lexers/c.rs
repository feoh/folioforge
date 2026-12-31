//! C and C++.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const C_WORDS: Words = &[
    (
        TokenKind::ControlFlow,
        &[
            "break", "case", "continue", "default", "do", "else", "for", "goto", "if", "return",
            "switch", "while",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "FILE",
            "_BitInt",
            "_Bool",
            "_Complex",
            "_Decimal128",
            "_Decimal32",
            "_Decimal64",
            "_Generic",
            "_Imaginary",
            "bool",
            "char",
            "char16_t",
            "char32_t",
            "complex",
            "const",
            "double",
            "float",
            "fpos_t",
            "imaginary",
            "int",
            "int16_t",
            "int32_t",
            "int64_t",
            "int8_t",
            "int_fast16_t",
            "int_fast32_t",
            "int_fast64_t",
            "int_fast8_t",
            "int_least16_t",
            "int_least32_t",
            "int_least64_t",
            "int_least8_t",
            "intmax_t",
            "intptr_t",
            "long",
            "max_align_t",
            "ptrdiff_t",
            "register",
            "restrict",
            "short",
            "sig_atomic_t",
            "signed",
            "size_t",
            "ssize_t",
            "static",
            "thread_local",
            "time_t",
            "uint16_t",
            "uint32_t",
            "uint64_t",
            "uint8_t",
            "uint_fast16_t",
            "uint_fast32_t",
            "uint_fast64_t",
            "uint_fast8_t",
            "uint_least16_t",
            "uint_least32_t",
            "uint_least64_t",
            "uint_least8_t",
            "uintmax_t",
            "uintptr_t",
            "unsigned",
            "va_list",
            "void",
            "volatile",
            "wchar_t",
            "wint_t",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "_Alignas",
            "_Alignof",
            "_Atomic",
            "_Noreturn",
            "_Static_assert",
            "_Thread_local",
            "alignas",
            "alignof",
            "auto",
            "constexpr",
            "enum",
            "extern",
            "false",
            "inline",
            "nullptr",
            "sizeof",
            "static_assert",
            "struct",
            "true",
            "typedef",
            "typeof",
            "typeof_unqual",
            "union",
        ],
    ),
];

const CPP_WORDS: Words = &[
    (
        TokenKind::Attribute,
        &[
            "const",
            "extern",
            "mutable",
            "register",
            "static",
            "thread_local",
            "volatile",
        ],
    ),
    (
        TokenKind::ControlFlow,
        &[
            "break",
            "case",
            "catch",
            "co_await",
            "co_return",
            "co_yield",
            "continue",
            "default",
            "do",
            "else",
            "for",
            "goto",
            "if",
            "return",
            "switch",
            "throw",
            "try",
            "while",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "FILE",
            "_Decimal128",
            "_Decimal32",
            "_Decimal64",
            "bool",
            "char",
            "char16_t",
            "char32_t",
            "char8_t",
            "clock_t",
            "div_t",
            "double",
            "fenv_t",
            "fexcept_t",
            "float",
            "fpos_t",
            "int",
            "int16_t",
            "int32_t",
            "int64_t",
            "int8_t",
            "int_fast16_t",
            "int_fast32_t",
            "int_fast64_t",
            "int_fast8_t",
            "int_least16_t",
            "int_least32_t",
            "int_least64_t",
            "int_least8_t",
            "intmax_t",
            "intptr_t",
            "long",
            "max_align_t",
            "nullptr_t",
            "off_t",
            "ptrdiff_t",
            "short",
            "sig_atomic_t",
            "signed",
            "size_t",
            "ssize_t",
            "time_t",
            "uint16_t",
            "uint32_t",
            "uint64_t",
            "uint8_t",
            "uint_fast16_t",
            "uint_fast32_t",
            "uint_fast64_t",
            "uint_fast8_t",
            "uint_least16_t",
            "uint_least32_t",
            "uint_least64_t",
            "uint_least8_t",
            "uintmax_t",
            "uintptr_t",
            "unsigned",
            "va_list",
            "void",
            "wchar_t",
            "wctrans_t",
            "wctype_t",
            "wint_t",
        ],
    ),
    (
        TokenKind::Extension,
        &["Q_OBJECT", "emit", "foreach", "signals", "slots", "typeof"],
    ),
    (
        TokenKind::Keyword,
        &[
            "alignas",
            "alignof",
            "and",
            "and_eq",
            "asm",
            "auto",
            "bitand",
            "bitor",
            "class",
            "compl",
            "concept",
            "const_cast",
            "consteval",
            "constexpr",
            "constinit",
            "decltype",
            "delete",
            "dynamic_cast",
            "enum",
            "explicit",
            "export",
            "false",
            "final",
            "friend",
            "import",
            "inline",
            "module",
            "namespace",
            "new",
            "noexcept",
            "not",
            "not_eq",
            "nullptr",
            "operator",
            "or",
            "or_eq",
            "override",
            "private",
            "protected",
            "public",
            "reinterpret_cast",
            "requires",
            "sizeof",
            "static_assert",
            "static_cast",
            "struct",
            "template",
            "this",
            "true",
            "typedef",
            "typeid",
            "typename",
            "union",
            "using",
            "virtual",
            "xor",
            "xor_eq",
        ],
    ),
];

const OPERATORS: &str = "+-*/%=<>!&|^~?:;,.()[]{}";

pub(super) fn run(lexer: &mut Lexer<'_>, is_cpp: bool) {
    let mut in_attribute = false;
    while let Some(character) = lexer.peek() {
        if character == '#' && lexer.at_line_start() {
            let start = lexer.position;
            directive(lexer, is_cpp);
            lexer.enclose(start);
        } else if is_cpp && lexer.starts_with("[[") {
            in_attribute = true;
            lexer.take(TokenKind::Operator, 2);
        } else if in_attribute && lexer.starts_with("]]") {
            in_attribute = false;
            lexer.take(TokenKind::Operator, 2);
        } else if in_attribute && is_word_character(character) {
            lexer.take_span(TokenKind::Attribute, is_word_character);
        } else {
            token(lexer, is_cpp, TokenKind::Normal);
        }
    }
}

/// Take one token. In a macro definition, unmarked text has its own kind.
fn token(lexer: &mut Lexer<'_>, is_cpp: bool, plain: TokenKind) {
    let Some(character) = lexer.peek() else {
        return;
    };
    let start = lexer.position;
    let rest = lexer.rest();
    if comment(lexer) || (is_cpp && raw_string(lexer)) {
        return;
    }
    let prefix = ["u8", "u", "U", "L", ""].into_iter().find(|prefix| {
        rest.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(['"', '\'']))
    });
    if let Some(prefix) = prefix {
        if rest[prefix.len()..].starts_with('"') {
            string(lexer, prefix.len(), is_cpp);
        } else {
            character_literal(lexer, prefix.len());
        }
        return lexer.enclose(start);
    }
    if character.is_ascii_digit()
        || (character == '.' && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()))
    {
        return number(lexer);
    }
    if character.is_alphabetic() || character == '_' {
        let word = lexer.word();
        if is_cpp && lexer.rest()[word.len()..].starts_with("::") {
            let kind = match word {
                "std" => Some(TokenKind::BuiltIn),
                "boost" => Some(TokenKind::Extension),
                _ => None,
            };
            if let Some(kind) = kind {
                lexer.take(kind, word.len() + 2);
                return lexer.take_span(TokenKind::Normal, is_word_character);
            }
        }
        let kind = word_kind(if is_cpp { CPP_WORDS } else { C_WORDS }, word).unwrap_or(
            if is_cpp && !word.starts_with('_') && (word.ends_with("_t") || word.ends_with("_type"))
            {
                TokenKind::Type
            } else if is_cpp && is_member_name(word) {
                TokenKind::Variable
            } else if is_cpp {
                TokenKind::Normal
            } else {
                plain
            },
        );
        return lexer.take(kind, word.len());
    }
    if OPERATORS.contains(character) {
        lexer.take_char(TokenKind::Operator);
    } else {
        lexer.take_char(plain);
    }
}

/// Names that the usual conventions reserve for data members and globals.
fn is_member_name(word: &str) -> bool {
    let is_name = word.starts_with(|character: char| character.is_ascii_lowercase());
    is_name
        && ((word.ends_with('_') && !word.ends_with("__"))
            || ["m_", "g_", "s_"]
                .iter()
                .any(|prefix| word.len() > 2 && word.starts_with(prefix)))
}

fn comment(lexer: &mut Lexer<'_>) -> bool {
    let rest = lexer.rest();
    let length = if rest.starts_with("//") {
        lexer.line_length()
    } else if rest.starts_with("/*") {
        lexer.length_through(2, "*/")
    } else {
        return false;
    };
    let is_documentation = ["///", "//!", "/**", "/*!"]
        .iter()
        .any(|open| rest.starts_with(open))
        && !["/**/", "/***", "////"]
            .iter()
            .any(|open| rest.starts_with(open));
    if is_documentation {
        super::doxygen::documentation(lexer, length);
    } else {
        lexer.comment(length);
    }
    true
}

fn raw_string(lexer: &mut Lexer<'_>) -> bool {
    let rest = lexer.rest();
    let Some(open) = ["R\"", "u8R\"", "uR\"", "UR\"", "LR\""]
        .into_iter()
        .find(|open| rest.starts_with(open))
    else {
        return false;
    };
    let Some(length) = rest[open.len()..].find('(').filter(|length| *length <= 16) else {
        return false;
    };
    let delimiter = &rest[open.len()..open.len() + length];
    let close = format!("){delimiter}\"");
    let start = open.len() + length + 1;
    let end = lexer.length_through(start, &close);
    lexer.take(TokenKind::String, start);
    if rest[..end].ends_with(&close) {
        lexer.take(TokenKind::VerbatimString, end - start - close.len());
        lexer.take(TokenKind::String, close.len());
    } else {
        lexer.take(TokenKind::VerbatimString, end - start);
    }
    true
}

/// The length and kind of the escape sequence at the start of `text`.
fn escape(text: &str) -> (TokenKind, usize) {
    let digits = |start: usize, limit: usize| {
        text.bytes()
            .skip(start)
            .take(limit)
            .take_while(u8::is_ascii_hexdigit)
            .count()
    };
    match text.as_bytes().get(1) {
        Some(b'x') if digits(2, 1) > 0 => (TokenKind::SpecialChar, 2 + digits(2, usize::MAX)),
        Some(b'u') if digits(2, 4) == 4 => (TokenKind::SpecialChar, 6),
        Some(b'U') if digits(2, 8) == 8 => (TokenKind::SpecialChar, 10),
        Some(b'0') => {
            let octal = |byte: &u8| (b'0'..=b'7').contains(byte);
            let length = text.bytes().skip(2).take(2).take_while(octal).count();
            (TokenKind::SpecialChar, 2 + length)
        }
        Some(
            b'a' | b'b' | b'e' | b'f' | b'n' | b'r' | b't' | b'v' | b'"' | b'\'' | b'?' | b'\\',
        ) => (TokenKind::SpecialChar, 2),
        Some(b'\n') | None => (TokenKind::Operator, 1),
        Some(_) => (
            TokenKind::Error,
            1 + text[1..].chars().next().map_or(0, char::len_utf8),
        ),
    }
}

/// The length of a `printf` conversion at the start of `text`, or zero.
fn conversion(text: &str) -> usize {
    let bytes = text.as_bytes();
    let run = |mut index: usize, accept: &[u8]| {
        while bytes.get(index).is_some_and(|byte| accept.contains(byte)) {
            index += 1;
        }
        index
    };
    let mut index = run(1, b"-+ #0'");
    index = run(index, b"0123456789*");
    if bytes.get(index) == Some(&b'.') {
        index = run(index + 1, b"0123456789*");
    }
    index = run(index, b"hlLqjzt");
    match bytes.get(index) {
        Some(b'%') if index == 1 => 2,
        Some(byte) if b"diouxXeEfFgGaAcspn".contains(byte) => index + 1,
        _ => 0,
    }
}

fn string(lexer: &mut Lexer<'_>, prefix: usize, is_cpp: bool) {
    lexer.take(TokenKind::String, prefix + 1);
    while let Some(character) = lexer.peek() {
        match character {
            '"' => {
                lexer.take(TokenKind::String, 1);
                if is_cpp {
                    let suffix = lexer.word();
                    let is_suffix = matches!(suffix, "s" | "sv");
                    lexer.take(TokenKind::BuiltIn, if is_suffix { suffix.len() } else { 0 });
                }
                return;
            }
            '\n' => return,
            '\\' => {
                let (kind, length) = escape(lexer.rest());
                if kind == TokenKind::Operator {
                    let line_end = usize::from(lexer.rest().len() > 1);
                    lexer.take(TokenKind::Operator, 1);
                    lexer.take(TokenKind::Normal, line_end);
                } else {
                    lexer.take(kind, length);
                }
            }
            '%' => match conversion(lexer.rest()) {
                0 => lexer.take(TokenKind::String, 1),
                length => lexer.take(TokenKind::SpecialChar, length),
            },
            _ => lexer.take_span(TokenKind::String, |character| {
                !matches!(character, '"' | '\n' | '\\' | '%')
            }),
        }
    }
}

fn character_literal(lexer: &mut Lexer<'_>, prefix: usize) {
    lexer.take(TokenKind::Character, prefix + 1);
    match lexer.peek() {
        Some('\\') => {
            let (kind, length) = escape(lexer.rest());
            lexer.take(kind, length);
        }
        Some('\'') => return lexer.take(TokenKind::Error, 1),
        Some('\n') | None => return,
        Some(_) => lexer.take_char(TokenKind::Character),
    }
    lexer.take_span(TokenKind::Error, |character| {
        !matches!(character, '\'' | '\n')
    });
    if lexer.peek() == Some('\'') {
        lexer.take(TokenKind::Character, 1);
    }
}

fn number(lexer: &mut Lexer<'_>) {
    let bytes = lexer.rest().as_bytes();
    let run = |mut index: usize, radix: u32| {
        while bytes
            .get(index)
            .is_some_and(|byte| char::from(*byte).is_digit(radix) || *byte == b'\'')
        {
            index += 1;
        }
        index
    };
    let second = bytes.get(1).map(u8::to_ascii_lowercase);
    let (radix, start) = match (bytes[0], second) {
        (b'0', Some(b'x')) => (16, 2),
        (b'0', Some(b'b')) => (2, 2),
        _ => (10, 0),
    };
    let mut end = run(start, radix);
    let mut kind = if radix == 10 {
        TokenKind::Number
    } else {
        TokenKind::BaseN
    };
    if radix != 2 {
        if bytes.get(end) == Some(&b'.') {
            kind = TokenKind::Float;
            end = run(end + 1, radix);
        }
        let marks: &[u8] = if radix == 16 { b"pP" } else { b"eE" };
        if bytes.get(end).is_some_and(|byte| marks.contains(byte)) {
            let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let exponent = run(end + 1 + sign, 10);
            if exponent > end + 1 + sign {
                kind = TokenKind::Float;
                end = exponent;
            }
        }
    }
    if kind == TokenKind::Number && bytes[0] == b'0' && end > 1 {
        let octal = bytes[1..end]
            .iter()
            .take_while(|byte| **byte < b'8')
            .count();
        if octal + 1 == end {
            kind = TokenKind::BaseN;
        } else {
            lexer.take(TokenKind::Number, 1);
            return lexer.take(TokenKind::Error, end - 1);
        }
    }
    lexer.take(kind, end);
    let suffix = lexer.word();
    let is_suffix = match kind {
        TokenKind::Float => matches!(suffix, "f" | "F" | "l" | "L"),
        _ => suffix.bytes().all(|byte| b"uUlLzZ".contains(&byte)),
    } || matches!(suffix, "h" | "min" | "s" | "ms" | "us" | "ns" | "i");
    lexer.take(TokenKind::BuiltIn, if is_suffix { suffix.len() } else { 0 });
}

fn directive(lexer: &mut Lexer<'_>, is_cpp: bool) {
    let kind = TokenKind::Preprocessor;
    let spaces = |lexer: &Lexer<'_>, start: usize| {
        let rest = &lexer.rest()[start..];
        rest.len() - rest.trim_start_matches([' ', '\t']).len()
    };
    let start = 1 + spaces(lexer, 1);
    let name_length = lexer.rest()[start..]
        .find(|character| !is_word_character(character))
        .unwrap_or(lexer.rest().len() - start);
    let name = &lexer.rest()[start..start + name_length];
    let line = &lexer.rest()[..lexer.line_length()];
    if name == "if" && matches!(line[start + name_length..].trim(), "0" | "false") {
        lexer.take(kind, line.len());
        return disabled(lexer);
    }
    let after = start + name_length + spaces(lexer, start + name_length);
    lexer.take(kind, after);
    match name {
        "include" => {
            let line = &lexer.rest()[..lexer.line_length()];
            let close = match line.chars().next() {
                Some('<') => '>',
                Some('"') => '"',
                _ => '\0',
            };
            if let Some(length) = line.get(1..).and_then(|line| line.find(close)) {
                lexer.take(TokenKind::Import, length + 2);
            }
        }
        "define" => {
            lexer.take_span(kind, is_word_character);
            while let Some(character) = lexer.peek() {
                match character {
                    '\n' => return,
                    '\\' if lexer.peek_at(1) == Some('\n') => {
                        lexer.take(TokenKind::Operator, 1);
                        lexer.take(TokenKind::Normal, 1);
                    }
                    '#' => lexer.take(TokenKind::Operator, 1),
                    _ => token(lexer, is_cpp, kind),
                }
            }
            return;
        }
        _ => {}
    }
    while let Some(character) = lexer.peek() {
        match character {
            '\n' => return,
            '\\' if lexer.peek_at(1) == Some('\n') => {
                lexer.take(TokenKind::Operator, 1);
                lexer.take(TokenKind::Normal, 1);
            }
            '/' if comment(lexer) => {}
            '_' if is_cpp && lexer.word() == "__cplusplus" => {
                lexer.take(TokenKind::Other, "__cplusplus".len());
            }
            _ => lexer.take_char(kind),
        }
    }
}

/// Code after `#if 0` is a comment as far as the directive that ends it.
fn disabled(lexer: &mut Lexer<'_>) {
    let mut depth = 0usize;
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        let name = line
            .trim_start()
            .strip_prefix('#')
            .map(str::trim_start)
            .unwrap_or_default();
        if name.starts_with("if") {
            depth += 1;
        } else if depth == 0 && (name.starts_with("el") || name.starts_with("endif")) {
            return;
        } else if name.starts_with("endif") {
            depth -= 1;
        }
        lexer.comment(line.len());
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}
