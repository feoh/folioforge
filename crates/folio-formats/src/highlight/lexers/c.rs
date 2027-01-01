//! C and C++.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};
use std::collections::HashSet;
use std::sync::LazyLock;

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

/// Macros of compilers and libraries that stand out where C defines them.
static C_MACROS: LazyLock<HashSet<&str>> =
    LazyLock::new(|| include_str!("words/c_macros.txt").lines().collect());
/// Directives of C. Another one is an error.
const C_DIRECTIVES: &[&str] = &[
    "define",
    "elif",
    "elifdef",
    "elifndef",
    "else",
    "embed",
    "endif",
    "error",
    "if",
    "ifdef",
    "ifndef",
    "include",
    "include_next",
    "line",
    "pragma",
    "undef",
    "warning",
];

const OPERATORS: &str = "+-*/%=<>!&|^~?:;,.()[]{}";

pub(super) fn run(lexer: &mut Lexer<'_>, is_cpp: bool) {
    let mut in_attribute = false;
    while let Some(character) = lexer.peek() {
        if character == '#' && lexer.at_line_start() {
            let start = lexer.position;
            directive(lexer, is_cpp);
            lexer.enclose(start);
        } else if !is_cpp && lexer.starts_with("[[") {
            c_attributes(lexer, false);
        } else if lexer.starts_with("[[") {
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
    if comment(lexer, plain != TokenKind::Normal) || (is_cpp && raw_string(lexer)) {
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
            character_literal(lexer, prefix, is_cpp);
        }
        return lexer.enclose(start);
    }
    if character.is_ascii_digit()
        || (character == '.' && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()))
    {
        return if is_cpp {
            number(lexer)
        } else {
            c_number(lexer, true)
        };
    }
    if character.is_alphabetic() || character == '_' {
        let word = lexer.word();
        if !is_cpp && !word.is_ascii() {
            return mixed_word(lexer, word, plain);
        }
        // The letters that can stand before a string are looked at by themselves.
        let plain = if !is_cpp && word.starts_with(['u', 'U', 'L', 'R']) {
            TokenKind::Normal
        } else {
            plain
        };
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
        // These characters do not part words in C.
        let joins = |next: Option<char>| matches!(next, Some('@' | '$' | '`'));
        if !is_cpp && (joins(lexer.previous()) || joins(lexer.peek_at(word.len()))) {
            return lexer.take(plain, word.len());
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

/// A name of C with letters beyond ASCII, which part its words.
fn mixed_word(lexer: &mut Lexer<'_>, word: &str, plain: TokenKind) {
    let mut rest = word;
    while let Some(character) = rest.chars().next() {
        if character.is_ascii_digit() {
            return;
        }
        let end = rest.find(|character: char| !character.is_ascii());
        let (kind, length) = match end.unwrap_or(rest.len()) {
            0 => (plain, character.len_utf8()),
            end if rest.starts_with(['u', 'U', 'L', 'R']) => (TokenKind::Normal, end),
            end => (plain, end),
        };
        lexer.take(kind, length);
        rest = &rest[length..];
    }
}

/// Attributes of C between `[[` and `]]`. They go on over lines, unless a macro ends
/// there.
fn c_attributes(lexer: &mut Lexer<'_>, in_macro: bool) {
    lexer.take(TokenKind::Operator, 2);
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        let word = lexer.word();
        // What a compiler adds stands out with its name.
        let added = ["gnu", "clang"]
            .contains(&word)
            .then(|| lexer.rest()[word.len()..].strip_prefix("::"))
            .flatten()
            .map(|name| {
                name.find(|character| !is_word_character(character))
                    .unwrap_or(name.len())
            })
            .filter(|length| *length > 0);
        if let Some(length) = added {
            lexer.take(TokenKind::Extension, word.len() + 2 + length);
        } else if !word.is_empty() && !character.is_ascii_digit() {
            lexer.take(TokenKind::Attribute, word.len());
        } else if lexer.starts_with("]]") {
            return lexer.take(TokenKind::Operator, 2);
        } else if character == '"' {
            string(lexer, 0, false);
            lexer.enclose(start);
        } else if character.is_ascii_digit() {
            c_number(lexer, false);
        } else if OPERATORS.contains(character) && !matches!(character, '{' | '}') {
            lexer.take_char(TokenKind::Operator);
        } else if in_macro && character == '\n' {
            return;
        } else if in_macro && character == '\\' && ends_line(lexer) {
            lexer.take(TokenKind::Operator, 1);
            lexer.take(TokenKind::Normal, usize::from(lexer.peek().is_some()));
        } else if character == '\n' {
            lexer.take_char(TokenKind::Normal);
        } else {
            lexer.take_char(TokenKind::Attribute);
        }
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

/// The length of the line here with those that a backslash before its end adds. In
/// documentation, two of them stand for one.
fn continued_line(text: &str, is_documentation: bool) -> usize {
    let mut end = 0;
    loop {
        let line = text[end..].find('\n').map_or(text.len(), |line| end + line);
        let marks = &text[end..line];
        let marks = marks.len() - marks.trim_end_matches('\\').len();
        if line == text.len() || marks == 0 || is_documentation && marks.is_multiple_of(2) {
            return line;
        }
        end = line + 1;
    }
}

/// Take the comment here. Documentation can go on in the next lines, but not in a
/// directive.
fn comment(lexer: &mut Lexer<'_>, in_directive: bool) -> bool {
    use super::doxygen;
    let rest = lexer.rest();
    if !rest.starts_with("//") {
        let documentation = doxygen::block_length(rest);
        if documentation > 0 {
            doxygen::documentation(lexer, documentation);
        } else if rest.starts_with("/*") {
            lexer.comment(lexer.length_through(2, "*/"));
        } else {
            return false;
        }
        return true;
    }
    if doxygen::line_length(rest) == 0 {
        lexer.comment(continued_line(rest, false));
        return true;
    }
    let mut end = continued_line(rest, true);
    let next_line = |end: usize| {
        let next = &rest[end..];
        let indent = next.len() - next.trim_start().len();
        let next = &next[indent..];
        (!in_directive && doxygen::line_length(next) > 0)
            .then(|| end + indent + continued_line(next, true))
    };
    while let Some(next) = next_line(end) {
        end = next;
    }
    let end = lexer.position + end;
    if !doxygen::by_definition(lexer, end - lexer.position) {
        // Line by line, some of it may keep within the limits.
        while lexer.position < end {
            lexer.take_span(TokenKind::Normal, char::is_whitespace);
            doxygen::documentation(lexer, lexer.line_length());
        }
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
    let Some(length) = super::find_within(&rest[open.len()..], b'(', 17) else {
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
fn escape(text: &str, is_cpp: bool) -> (TokenKind, usize) {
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
            let limit = if is_cpp { 2 } else { usize::MAX };
            let length = text.bytes().skip(2).take(limit).take_while(octal).count();
            (TokenKind::SpecialChar, 2 + length)
        }
        Some(first @ (b'u' | b'U')) if !is_cpp => {
            let most = if *first == b'u' { 3 } else { 7 };
            let rest = text[2..].chars().take(most);
            let rest = rest.take_while(|next| !matches!(next, '"' | '\n'));
            (
                TokenKind::Error,
                2 + rest.map(char::len_utf8).sum::<usize>(),
            )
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
fn conversion(text: &str, is_cpp: bool) -> usize {
    if !is_cpp {
        return c_conversion(text);
    }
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

/// The same for C, which has more of them.
fn c_conversion(text: &str) -> usize {
    let bytes = text.as_bytes();
    let run = |start: usize, accept: &[u8]| {
        let rest = bytes.iter().skip(start);
        start + rest.take_while(|byte| accept.contains(byte)).count()
    };
    let number = |start: usize| match bytes.get(start) {
        Some(b'*') => start + 1,
        _ => run(start, b"0123456789"),
    };
    let mut start = number(run(1, b"-+ #0"));
    if bytes.get(start) == Some(&b'.') {
        let end = number(start + 1);
        if end == start + 1 {
            return 0;
        }
        start = end;
    }
    const WHOLE: &[u8] = b"diouxXbn";
    const FLOATING: &[u8] = b"eEfFgGaA";
    let lengths: [(&str, &[u8]); 21] = [
        ("hh", WHOLE),
        ("h", WHOLE),
        ("ll", WHOLE),
        ("l", b"diouxXbneEfFgGaAcs"),
        ("j", WHOLE),
        ("z", WHOLE),
        ("t", WHOLE),
        ("w8", WHOLE),
        ("w16", WHOLE),
        ("w32", WHOLE),
        ("w64", WHOLE),
        ("wf8", WHOLE),
        ("wf16", WHOLE),
        ("wf32", WHOLE),
        ("wf64", WHOLE),
        ("L", FLOATING),
        ("H", FLOATING),
        ("DD", FLOATING),
        ("D", FLOATING),
        ("", b"diouxXbneEfFgGaAcsp%"),
        ("", b""),
    ];
    let rest = &text[start..];
    lengths
        .iter()
        .find(|(length, kinds)| {
            let kind = rest
                .strip_prefix(length)
                .and_then(|rest| rest.bytes().next());
            kind.is_some_and(|kind| kinds.contains(&kind))
        })
        .map_or(0, |(length, _)| start + length.len() + 1)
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
                let (kind, length) = escape(lexer.rest(), is_cpp);
                if kind == TokenKind::Operator {
                    let line_end = usize::from(lexer.rest().len() > 1);
                    lexer.take(TokenKind::Operator, 1);
                    lexer.take(TokenKind::Normal, line_end);
                } else {
                    lexer.take(kind, length);
                }
            }
            '%' => match conversion(lexer.rest(), is_cpp) {
                0 => lexer.take(TokenKind::String, 1),
                length => lexer.take(TokenKind::SpecialChar, length),
            },
            _ => lexer.take_span(TokenKind::String, |character| {
                !matches!(character, '"' | '\n' | '\\' | '%')
            }),
        }
    }
}

fn character_literal(lexer: &mut Lexer<'_>, prefix: &str, is_cpp: bool) {
    lexer.take(TokenKind::Character, prefix.len() + 1);
    match lexer.peek() {
        Some('\\') if !is_cpp && ends_line(lexer) => {
            return lexer.take(TokenKind::Character, 1);
        }
        Some('\\') if !is_cpp => {
            let rest = lexer.rest();
            let octal = |byte: &u8| (b'0'..=b'7').contains(byte);
            let digits = rest.bytes().skip(1).take(3).take_while(octal).count();
            let is_wide = matches!(prefix, "L" | "u" | "U");
            let (kind, length) = match escape(rest, false) {
                _ if is_wide && digits > 0 => (TokenKind::SpecialChar, 1 + digits),
                (TokenKind::SpecialChar, _) if !is_wide && rest[1..].starts_with(['u', 'U']) => {
                    (TokenKind::Character, 1)
                }
                (TokenKind::Error, _) => (TokenKind::Character, 1),
                escape => escape,
            };
            lexer.take(kind, length);
        }
        Some('\\') => {
            let (kind, length) = escape(lexer.rest(), true);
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

/// A number of C with its suffix. What else is joined to it is an error, and so is a
/// fraction where only whole numbers count.
fn c_number(lexer: &mut Lexer<'_>, has_fractions: bool) {
    let rest = lexer.rest();
    let bytes = rest.as_bytes();
    // Digits, with single marks between them.
    let run = |start: usize, radix: u32| {
        let is_digit = |index: usize| {
            bytes
                .get(index)
                .is_some_and(|byte| char::from(*byte).is_digit(radix))
        };
        let mut end = start;
        while is_digit(end) || end > start && bytes.get(end) == Some(&b'\'') && is_digit(end + 1) {
            end += 1;
        }
        end
    };
    let exponent = |end: usize, marks: &[u8]| {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let after = run(end + 1 + sign, 10);
        (bytes.get(end).is_some_and(|byte| marks.contains(byte)) && after > end + 1 + sign)
            .then_some(after)
    };
    let floating = |start: usize, radix: u32, marks: &[u8]| {
        if !has_fractions {
            return None;
        }
        let mut end = run(start, radix);
        let has_whole = end > start;
        let has_point = bytes.get(end) == Some(&b'.');
        if has_point {
            let after = run(end + 1, radix);
            if !has_whole && after == end + 1 {
                return None;
            }
            end = after;
        }
        match exponent(end, marks) {
            Some(after) if has_whole || has_point => Some(after),
            _ => has_point.then_some(end),
        }
    };
    let second = bytes.get(1).map(u8::to_ascii_lowercase);
    let (kind, end) = match second.filter(|_| bytes[0] == b'0') {
        Some(b'x') => match (floating(2, 16, b"pP"), run(2, 16)) {
            (Some(end), _) => (TokenKind::Float, end),
            (None, 2) => (TokenKind::Number, 1),
            (None, end) => (TokenKind::BaseN, end),
        },
        Some(b'b') => match run(2, 2) {
            2 => (TokenKind::Number, 1),
            end => (TokenKind::BaseN, end),
        },
        _ => match floating(0, 10, b"eE") {
            Some(end) => (TokenKind::Float, end),
            None if bytes[0] != b'0' => (TokenKind::Number, run(0, 10)),
            None => match run(1, 8) {
                1 => (TokenKind::Number, 1),
                end => (TokenKind::BaseN, end),
            },
        },
    };
    lexer.take(kind, end);
    let rest = &rest[end..];
    let suffix = if kind == TokenKind::Float {
        ["df", "dl", "dd", "DF", "DL", "DD", "f", "F", "l", "L"]
            .into_iter()
            .find(|suffix| rest.starts_with(suffix))
            .map_or(0, str::len)
    } else {
        let end = rest.find(|character| !is_word_character(character));
        let suffix = &rest[..end.unwrap_or(rest.len())];
        let size = suffix.trim_matches(['u', 'U']);
        let signs = suffix.len() - size.len();
        let is_suffix = match size {
            "" => signs == 1,
            _ => signs < 2 && ["l", "L", "ll", "LL", "wb", "WB"].contains(&size),
        };
        if is_suffix { suffix.len() } else { 0 }
    };
    lexer.take(TokenKind::BuiltIn, suffix);
    lexer.take_span(TokenKind::Error, |character| {
        character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '\'')
    });
}

/// Whether nothing comes after the character here on its line.
fn ends_line(lexer: &Lexer<'_>) -> bool {
    matches!(lexer.peek_at(1), Some('\n') | None)
}

/// What comes up to the name of a macro in C. Only comments, line ends and known
/// names stand out there.
fn macro_name(lexer: &mut Lexer<'_>, plain: TokenKind) {
    let mut before = ' ';
    while let Some(character) = lexer.peek() {
        let is_name = character.is_ascii_alphabetic() || character == '_';
        if character == '\n' {
            return;
        } else if character == '\\' && ends_line(lexer) {
            lexer.take(TokenKind::Operator, 1);
            lexer.take(TokenKind::Normal, usize::from(lexer.peek().is_some()));
        } else if lexer.starts_with("//") {
            lexer.take(TokenKind::Error, lexer.line_length());
        } else if lexer.starts_with("/*") {
            comment(lexer, true);
        } else if is_name && !is_word_character(before) {
            let length = lexer.span(|next| next.is_ascii_alphanumeric() || next == '_');
            if !C_MACROS.contains(&lexer.rest()[..length]) {
                return lexer.take(plain, length);
            }
            lexer.take(TokenKind::Other, length);
        } else {
            lexer.take_char(plain);
        }
        before = lexer.previous().unwrap_or(' ');
    }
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
    if !is_cpp {
        let is_number = name.starts_with(|first: char| first.is_ascii_digit());
        // Only the one for macros needs its small letters.
        let lower = name.to_ascii_lowercase();
        let after = lexer.rest()[start + name_length..].chars().next();
        let is_known =
            C_DIRECTIVES.contains(&lower.as_str()) && !matches!(after, Some('@' | '$' | '`'));
        if !is_number && (!is_known || lower == "define" && name != lower) {
            let length = lexer.line_length();
            let known = match length {
                1 => 0,
                _ if start == length => 1,
                _ => start,
            };
            lexer.take(kind, known);
            return lexer.take(TokenKind::Error, continued_line(lexer.rest(), false));
        }
    }
    let line = &lexer.rest()[..lexer.line_length()];
    if name == "if" && matches!(line[start + name_length..].trim(), "0" | "false") {
        lexer.take(kind, line.len());
        return disabled(lexer, is_cpp);
    }
    let after = start + name_length + spaces(lexer, start + name_length);
    lexer.take(kind, after);
    match name {
        _ if name.eq_ignore_ascii_case("include") || name == "include_next" => {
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
            if is_cpp {
                lexer.take_span(kind, is_word_character);
            } else {
                macro_name(lexer, kind);
            }
            while let Some(character) = lexer.peek() {
                match character {
                    '\n' => return,
                    '\\' if ends_line(lexer) => {
                        lexer.take(TokenKind::Operator, 1);
                        lexer.take(TokenKind::Normal, usize::from(lexer.peek().is_some()));
                    }
                    '#' => lexer.take(TokenKind::Operator, 1),
                    '[' if !is_cpp && lexer.starts_with("[[") => {
                        c_attributes(lexer, true);
                    }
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
            '\\' if ends_line(lexer) => {
                lexer.take(TokenKind::Operator, 1);
                lexer.take(TokenKind::Normal, usize::from(lexer.peek().is_some()));
            }
            '/' if comment(lexer, true) => {}
            '_' if is_cpp && lexer.word() == "__cplusplus" => {
                lexer.take(TokenKind::Other, "__cplusplus".len());
            }
            _ => lexer.take_char(kind),
        }
    }
}

/// Code after `#if 0` is a comment as far as the directive that ends it.
fn disabled(lexer: &mut Lexer<'_>, is_cpp: bool) {
    let mut depth = 0usize;
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        let directive = line.trim_start().strip_prefix('#');
        let name = directive.map(str::trim_start).unwrap_or_default();
        if name.starts_with("if") {
            depth += 1;
        } else if depth == 0 && (name.starts_with("el") || name.starts_with("endif")) {
            if !is_cpp {
                // The rest of its line is code.
                let end = name.find(|next| !is_word_character(next));
                let blanks = line.len() - line.trim_start().len();
                lexer.comment(blanks);
                let start = line.len() - name.len() - blanks;
                let length = start + end.unwrap_or(name.len());
                lexer.take(TokenKind::Preprocessor, length);
            }
            return;
        } else if name.starts_with("endif") {
            depth -= 1;
        }
        if is_cpp {
            lexer.comment(line.len());
        } else {
            disabled_line(lexer);
        }
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}

/// Take a line of C that is switched off. Its strings and comments still count, and
/// a comment can go on in the next lines.
fn disabled_line(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek().filter(|next| *next != '\n') {
        let start = lexer.position;
        if character == '"' {
            string(lexer, 0, false);
            lexer.enclose(start);
        } else if !comment(lexer, true) {
            let line = &lexer.rest()[..lexer.line_length()];
            let first = character.len_utf8();
            let next = line[first..].find(['"', '/']);
            lexer.comment(next.map_or(line.len(), |next| first + next));
        }
    }
}
