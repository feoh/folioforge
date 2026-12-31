use super::{Lexer, TokenKind, contains};

const DEFINITIONS: &[&str] = &[
    "and", "class", "def", "del", "global", "in", "is", "lambda", "nonlocal", "not", "or",
];
const FLOW: &[&str] = &[
    "assert", "async", "await", "break", "continue", "elif", "else", "except", "finally", "for",
    "if", "pass", "raise", "return", "try", "while", "with", "yield",
];
const VARIABLES: &[&str] = &[
    "Ellipsis",
    "False",
    "None",
    "NotImplemented",
    "True",
    "__all__",
    "__class__",
    "__debug__",
    "__file__",
    "__name__",
    "__qualname__",
    "__slots__",
    "self",
];
const BUILT_INS: &[&str] = &[
    "__import__",
    "abs",
    "aiter",
    "all",
    "anext",
    "any",
    "apply",
    "ascii",
    "basestring",
    "bin",
    "bool",
    "breakpoint",
    "buffer",
    "bytearray",
    "bytes",
    "callable",
    "chr",
    "classmethod",
    "cmp",
    "coerce",
    "compile",
    "complex",
    "delattr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "execfile",
    "file",
    "filter",
    "float",
    "format",
    "frozenset",
    "getattr",
    "globals",
    "hasattr",
    "hash",
    "help",
    "hex",
    "id",
    "input",
    "int",
    "intern",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "list",
    "locals",
    "long",
    "map",
    "max",
    "memoryview",
    "min",
    "next",
    "object",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "property",
    "range",
    "raw_input",
    "reduce",
    "reload",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "staticmethod",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "unichr",
    "unicode",
    "vars",
    "xrange",
    "zip",
];
const EXCEPTIONS: &[&str] = &[
    "ArithmeticError",
    "AssertionError",
    "AttributeError",
    "BaseException",
    "BlockingIOError",
    "BrokenPipeError",
    "BufferError",
    "BytesWarning",
    "ChildProcessError",
    "ConnectionAbortedError",
    "ConnectionError",
    "ConnectionRefusedError",
    "ConnectionResetError",
    "DeprecationWarning",
    "EOFError",
    "EncodingWarning",
    "EnvironmentError",
    "Exception",
    "FileExistsError",
    "FileNotFoundError",
    "FloatingPointError",
    "FutureWarning",
    "GeneratorExit",
    "IOError",
    "ImportError",
    "ImportWarning",
    "IndentationError",
    "IndexError",
    "InterruptedError",
    "IsADirectoryError",
    "KeyError",
    "KeyboardInterrupt",
    "LookupError",
    "MemoryError",
    "ModuleNotFoundError",
    "NameError",
    "NotADirectoryError",
    "NotImplementedError",
    "OSError",
    "OverflowError",
    "PendingDeprecationWarning",
    "PermissionError",
    "ProcessLookupError",
    "RecursionError",
    "ReferenceError",
    "ResourceWarning",
    "RuntimeError",
    "RuntimeWarning",
    "StopAsyncIteration",
    "StopIteration",
    "SyntaxError",
    "SyntaxWarning",
    "SystemError",
    "SystemExit",
    "TabError",
    "TimeoutError",
    "TypeError",
    "UnboundLocalError",
    "UnicodeDecodeError",
    "UnicodeEncodeError",
    "UnicodeError",
    "UnicodeTranslateError",
    "UnicodeWarning",
    "UserWarning",
    "ValueError",
    "Warning",
    "ZeroDivisionError",
];
/// Names of special methods, without their underscores.
const METHODS: &[&str] = &[
    "init",
    "new",
    "del",
    "repr",
    "str",
    "bytes",
    "format",
    "lt",
    "le",
    "eq",
    "ne",
    "gt",
    "ge",
    "hash",
    "bool",
    "getattr",
    "getattribute",
    "setattr",
    "delattr",
    "dir",
    "get",
    "set",
    "delete",
    "init_subclass",
    "set_name",
    "instancecheck",
    "subclasscheck",
    "class_getitem",
    "call",
    "len",
    "length_hint",
    "getitem",
    "setitem",
    "delitem",
    "missing",
    "iter",
    "reversed",
    "contains",
    "add",
    "sub",
    "mul",
    "matmul",
    "truediv",
    "floordiv",
    "mod",
    "divmod",
    "pow",
    "lshift",
    "rshift",
    "and",
    "xor",
    "or",
    "radd",
    "rsub",
    "rmul",
    "rmatmul",
    "rtruediv",
    "rfloordiv",
    "rmod",
    "rdivmod",
    "rpow",
    "rlshift",
    "rrshift",
    "rand",
    "rxor",
    "ror",
    "iadd",
    "isub",
    "imul",
    "imatmul",
    "itruediv",
    "ifloordiv",
    "imod",
    "ipow",
    "ilshift",
    "irshift",
    "iand",
    "ixor",
    "ior",
    "neg",
    "pos",
    "abs",
    "invert",
    "complex",
    "int",
    "float",
    "round",
    "trunc",
    "floor",
    "ceil",
    "index",
    "enter",
    "exit",
    "await",
    "aiter",
    "anext",
    "aenter",
    "aexit",
    "prepare",
    "div",
    "cmp",
    "nonzero",
    "unicode",
    "long",
    "oct",
    "hex",
    "coerce",
    "getslice",
    "setslice",
    "delslice",
    "idiv",
    "rdiv",
    "rcmp",
    "next",
];

/// Expressions nested in format strings are followed this deep.
const MAX_NESTING: usize = 32;

pub(super) fn run(lexer: &mut Lexer<'_>) {
    code(lexer, 0);
}

/// Lex code. Inside a format string this ends after the closing brace of the
/// replacement field.
fn code(lexer: &mut Lexer<'_>, nesting: usize) {
    let mut brackets = 0_usize;
    while let Some(character) = lexer.peek() {
        let in_field = nesting > 0 && brackets == 0;
        if let Some(length) = field_end_length(lexer.rest()).filter(|_| in_field) {
            return lexer.take(TokenKind::SpecialChar, length);
        }
        match character {
            '#' => {
                let length = lexer.line_length();
                lexer.comment(length);
            }
            '@' if lexer.at_line_start() && brackets == 0 => {
                let name = lexer.rest()[1..]
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.')));
                let length = 1 + name.unwrap_or(lexer.rest().len() - 1);
                let kind = if length > 1 {
                    TokenKind::Attribute
                } else {
                    TokenKind::Operator
                };
                lexer.take(kind, length);
            }
            '"' | '\'' => string(lexer, 0, nesting, brackets == 0),
            '0'..='9' => number(lexer),
            '.' if lexer.rest()[1..].starts_with(|next: char| next.is_ascii_digit()) => {
                number(lexer);
            }
            '(' | '[' | '{' => {
                brackets += 1;
                lexer.take_char(TokenKind::Normal);
            }
            ')' | ']' | '}' if !in_field => {
                brackets = brackets.saturating_sub(1);
                lexer.take_char(TokenKind::Normal);
            }
            ',' | '.' | ':' | '?' | '$' | '`' | '\\' | ')' | ']' if in_field => {
                lexer.take_char(TokenKind::SpecialChar);
            }
            _ if in_field && !character.is_ascii() => lexer.take_char(TokenKind::SpecialChar),
            '\\' => {
                let kind = if lexer.rest()[1..].starts_with('\n') || lexer.rest().len() == 1 {
                    TokenKind::Operator
                } else {
                    TokenKind::Normal
                };
                lexer.take_char(kind);
            }
            ':' if lexer.starts_with(":=") => lexer.take(TokenKind::Operator, 2),
            _ if character.is_alphabetic() || character == '_' => word(lexer, nesting, brackets),
            _ if "=+-*/%<>!|&^~;@".contains(character) => lexer.take_char(TokenKind::Operator),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

/// Length of the conversion, the format and the brace that end a replacement
/// field. Any other format, such as one with a field in it, is read as code.
fn field_end_length(source: &str) -> Option<usize> {
    let mut rest = source;
    if let Some(conversion) = rest.strip_prefix('!') {
        rest = conversion.strip_prefix(['r', 's', 'a'])?;
    }
    if let Some(format) = rest.strip_prefix(':') {
        let skip_one =
            |text: &str, marks: &str| usize::from(text.starts_with(|first| marks.contains(first)));
        let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
        rest = format;
        let filled = format
            .char_indices()
            .nth(1)
            .filter(|(_, mark)| !format.starts_with('\n') && "<>=^".contains(*mark));
        rest = match filled {
            Some((align, _)) => &rest[align + 1..],
            None => &rest[skip_one(rest, "<>=^")..],
        };
        for marks in ["+- ", "z", "#", "0"] {
            rest = &rest[skip_one(rest, marks)..];
        }
        rest = &rest[digits(rest)..];
        rest = &rest[skip_one(rest, ",_")..];
        if let Some(precision) = rest.strip_prefix('.')
            && digits(precision) > 0
        {
            rest = &precision[digits(precision)..];
            rest = &rest[skip_one(rest, ",_")..];
        }
        rest = &rest[skip_one(rest, "bcdeEfFgGnosxX%")..];
    }
    rest.starts_with('}').then(|| source.len() - rest.len() + 1)
}

fn word(lexer: &mut Lexer<'_>, nesting: usize, brackets: usize) {
    let mut word = lexer.word();
    if nesting > 0 && brackets == 0 {
        let end = word.find(|character: char| !character.is_ascii());
        word = &word[..end.unwrap_or(word.len())];
    }
    let next = lexer.rest()[word.len()..].chars().next();
    let is_prefix = matches!(next, Some('"' | '\''))
        && matches!(
            word.to_ascii_lowercase().as_str(),
            "b" | "u" | "r" | "f" | "br" | "rb" | "fr" | "rf"
        );
    if is_prefix {
        return string(lexer, word.len(), nesting, false);
    }
    let special = word
        .strip_prefix("__")
        .and_then(|name| name.strip_suffix("__"));
    let starts_match = matches!(word, "match" | "case")
        && lexer.at_line_start()
        && lexer.rest()[word.len()..]
            .strip_prefix(' ')
            .is_some_and(|rest| !rest.starts_with('='));
    let kind = if matches!(word, "import" | "from" | "as") {
        TokenKind::Import
    } else if contains(DEFINITIONS, word) {
        TokenKind::Keyword
    } else if contains(FLOW, word) || (starts_match && brackets == 0) {
        TokenKind::ControlFlow
    } else if contains(VARIABLES, word) {
        TokenKind::Variable
    } else if contains(BUILT_INS, word) {
        TokenKind::BuiltIn
    } else if contains(EXCEPTIONS, word) {
        TokenKind::Preprocessor
    } else if special.is_some_and(|name| contains(METHODS, name)) {
        TokenKind::Function
    } else {
        TokenKind::Normal
    };
    lexer.take(kind, word.len());
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let digits = |from: usize, matches: fn(&u8) -> bool| {
        rest[from..]
            .bytes()
            .take_while(|byte| matches(byte) || *byte == b'_')
            .count()
    };
    let decimal = |from| digits(from, u8::is_ascii_digit);
    let radix = |marks: [char; 2], matches: fn(&u8) -> bool| {
        rest[1..]
            .starts_with(marks)
            .then(|| digits(2, matches))
            .filter(|count| rest.starts_with('0') && *count > 0)
    };
    let based = radix(['x', 'X'], u8::is_ascii_hexdigit)
        .or_else(|| radix(['b', 'B'], |byte| matches!(byte, b'0' | b'1')))
        .or_else(|| radix(['o', 'O'], |byte| matches!(byte, b'0'..=b'7')));
    let (kind, length) = if let Some(count) = based {
        (TokenKind::BaseN, 2 + count)
    } else {
        let mut end = decimal(0);
        let mut kind = TokenKind::Number;
        if rest.starts_with('0') && end > 1 && !rest[..end].bytes().all(|byte| byte == b'0') {
            end = 1;
        } else {
            if rest[end..].starts_with('.') {
                kind = TokenKind::Float;
                end += 1 + decimal(end + 1);
            }
            if rest[end..].starts_with(['e', 'E']) {
                let sign = usize::from(rest[end + 1..].starts_with(['+', '-']));
                let count = decimal(end + 1 + sign);
                if count > 0 {
                    kind = TokenKind::Float;
                    end += 1 + sign + count;
                }
            }
            if rest[end..].starts_with(['j', 'J']) {
                kind = TokenKind::Other;
                end += 1;
            } else if kind == TokenKind::Number && rest[end..].starts_with(['l', 'L']) {
                end += 1;
            }
        }
        (kind, end)
    };
    lexer.take(kind, length);
    let trailing = lexer.word().len();
    lexer.take(TokenKind::Error, trailing);
}

/// Lex a string with a prefix of `prefix` bytes. At the start of a statement
/// it is documentation.
fn string(lexer: &mut Lexer<'_>, prefix: usize, nesting: usize, may_document: bool) {
    let marks = lexer.rest()[..prefix].to_ascii_lowercase();
    let quote = &lexer.rest()[prefix..=prefix];
    let triple = quote.repeat(3);
    let is_long = lexer.rest()[prefix..].starts_with(&triple);
    let end = if is_long { triple.as_str() } else { quote };
    let is_raw = marks.contains('r');
    let is_format = marks.contains('f');
    let is_documentation = may_document && nesting == 0 && lexer.at_line_start();
    let kind = if is_documentation {
        TokenKind::Comment
    } else if is_raw {
        TokenKind::VerbatimString
    } else if is_format {
        TokenKind::SpecialString
    } else {
        TokenKind::String
    };
    lexer.take(kind, prefix + end.len());
    while let Some(character) = lexer.peek() {
        if lexer.starts_with(end) {
            return lexer.take(kind, end.len());
        }
        if character == '\n' && !is_long {
            return;
        }
        if is_format && character == '{' && !lexer.starts_with("{{") && nesting < MAX_NESTING {
            replacement_field(lexer, nesting);
        } else if is_format && (lexer.starts_with("{{") || lexer.starts_with("}}")) {
            lexer.take(TokenKind::Character, 2);
        } else if is_format && character == '}' {
            lexer.take(TokenKind::Error, 1);
        } else if is_raw {
            pattern_character(lexer, kind, end);
        } else if character == '\\' {
            escape(lexer, kind, is_format);
        } else if !is_format && !is_documentation && matches!(character, '%' | '{' | '}') {
            let length = placeholder_length(lexer.nearby());
            if length > 0 {
                lexer.take(TokenKind::SpecialChar, length);
            } else {
                lexer.take_char(kind);
            }
        } else {
            lexer.take_char(kind);
        }
    }
}

fn replacement_field(lexer: &mut Lexer<'_>, nesting: usize) {
    lexer.take(TokenKind::SpecialChar, 1);
    code(lexer, nesting + 1);
}

fn escape(lexer: &mut Lexer<'_>, kind: TokenKind, is_format: bool) {
    let body = &lexer.rest()[1..];
    let hexadecimal = |count: usize| {
        let digits = body[1..].bytes().take(count);
        digits.take_while(u8::is_ascii_hexdigit).count() == count
    };
    let length = match body.chars().next() {
        Some('\\' | '\'' | '"' | 'a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v') => 1,
        Some('x') if hexadecimal(2) => 3,
        Some('u') if hexadecimal(4) => 5,
        Some('U') if hexadecimal(8) => 9,
        Some('N') if body[1..].starts_with('{') => {
            super::cut(body).find('}').map_or(0, |end| end + 1)
        }
        Some('0'..='7') => body
            .bytes()
            .take(3)
            .take_while(|byte| matches!(byte, b'0'..=b'7'))
            .count(),
        Some('\n') | None => {
            return lexer.take(TokenKind::Operator, 1);
        }
        _ => 0,
    };
    if length > 0 {
        lexer.take(TokenKind::Character, 1 + length);
    } else {
        lexer.take(TokenKind::Error, 1);
        // In a format string a field can follow.
        if !is_format && lexer.peek().is_some_and(|next| next != '\n') {
            lexer.take_char(kind);
        }
    }
}

/// Length of a `%` conversion or a `{}` replacement field.
fn placeholder_length(source: &str) -> usize {
    if source.starts_with("{{") || source.starts_with("}}") || source.starts_with("%%") {
        return 2;
    }
    if let Some(field) = source.strip_prefix('{') {
        let Some(end) = field.find(['}', '\n', '"', '\'']) else {
            return 0;
        };
        let name_end = field[..end].find(['!', ':']).unwrap_or(end);
        let is_name = field[..name_end]
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'));
        return if is_name && field[end..].starts_with('}') {
            end + 2
        } else {
            0
        };
    }
    let Some(mut rest) = source.strip_prefix('%') else {
        return 0;
    };
    if rest.starts_with('(') {
        let Some(end) = rest.find(')').filter(|end| !rest[..*end].contains('\n')) else {
            return 0;
        };
        rest = &rest[end + 1..];
    }
    rest = rest.trim_start_matches(['#', '0', '-', ' ', '+']);
    rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '*' | '.'));
    rest = rest.trim_start_matches(['h', 'l', 'L']);
    if rest.starts_with(|c| "diouxXeEfFgGcrsa".contains(c)) {
        source.len() - rest.len() + 1
    } else {
        0
    }
}

/// One element of a raw string, read as a regular expression.
fn pattern_character(lexer: &mut Lexer<'_>, kind: TokenKind, end: &str) {
    let rest = lexer.nearby();
    let Some(character) = lexer.peek() else {
        return;
    };
    match character {
        '\\' => {
            let next = rest[1..].chars().next();
            let kind = match next {
                Some('d' | 'D' | 's' | 'S' | 'w' | 'W' | 'b' | 'B' | 'A' | 'Z') => {
                    TokenKind::Number
                }
                _ => TokenKind::Character,
            };
            lexer.take(kind, 1 + next.map_or(0, char::len_utf8));
        }
        '.' | '^' | '$' => lexer.take_char(TokenKind::Number),
        '*' | '+' | '?' => lexer.take_char(TokenKind::Operator),
        '(' | ')' => lexer.take_char(TokenKind::Keyword),
        '|' => lexer.take_char(TokenKind::ControlFlow),
        '{' => {
            let close = rest.find('}').filter(|close| {
                *close > 1
                    && rest[1..*close]
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b',')
            });
            match close {
                Some(close) => lexer.take(TokenKind::Operator, close + 1),
                None => lexer.take_char(kind),
            }
        }
        '[' => {
            let limit = rest.find(end).unwrap_or(rest.len());
            match rest[1..limit].find([']', '\n']) {
                Some(close) if rest[1 + close..].starts_with(']') => {
                    lexer.take(TokenKind::Preprocessor, close + 2);
                }
                _ => lexer.take_char(kind),
            }
        }
        _ => lexer.take_char(kind),
    }
}
