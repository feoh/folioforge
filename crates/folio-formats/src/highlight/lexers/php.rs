//! PHP.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (
        TokenKind::BuiltIn,
        &[
            "ArrayAccess",
            "ArrayIterator",
            "ArrayObject",
            "Closure",
            "Countable",
            "DateInterval",
            "DateTime",
            "DateTimeImmutable",
            "DateTimeZone",
            "Error",
            "ErrorException",
            "Exception",
            "Generator",
            "InvalidArgumentException",
            "Iterator",
            "IteratorAggregate",
            "JsonSerializable",
            "LogicException",
            "PDO",
            "PDOException",
            "RuntimeException",
            "Serializable",
            "SplObjectStorage",
            "Stringable",
            "Throwable",
            "Traversable",
            "TypeError",
            "__construct",
            "__get",
            "stdClass",
        ],
    ),
    (
        TokenKind::ControlFlow,
        &[
            "break",
            "case",
            "catch",
            "continue",
            "default",
            "die",
            "do",
            "else",
            "elseif",
            "endfor",
            "endforeach",
            "endif",
            "endswitch",
            "endwhile",
            "exit",
            "finally",
            "for",
            "foreach",
            "goto",
            "if",
            "match",
            "return",
            "switch",
            "throw",
            "try",
            "while",
            "yield",
        ],
    ),
    (
        TokenKind::Constant,
        &[
            "E_ALL",
            "PHP_EOL",
            "PHP_INT_MAX",
            "__CLASS__",
            "__DIR__",
            "__FILE__",
            "__FUNCTION__",
            "__LINE__",
            "__METHOD__",
            "__NAMESPACE__",
        ],
    ),
    (
        TokenKind::Type,
        &[
            "array", "bool", "float", "int", "iterable", "mixed", "never", "object", "readonly",
            "string", "void",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "FALSE",
            "NULL",
            "TRUE",
            "abstract",
            "as",
            "callable",
            "class",
            "clone",
            "const",
            "declare",
            "echo",
            "empty",
            "enddeclare",
            "enum",
            "eval",
            "extends",
            "false",
            "final",
            "fn",
            "function",
            "global",
            "implements",
            "include",
            "include_once",
            "instanceof",
            "insteadof",
            "interface",
            "isset",
            "list",
            "namespace",
            "new",
            "null",
            "parent",
            "print",
            "private",
            "protected",
            "public",
            "require",
            "require_once",
            "resource",
            "self",
            "static",
            "trait",
            "true",
            "unset",
            "use",
            "var",
        ],
    ),
    (TokenKind::Operator, &["and", "or", "xor"]),
];

const FUNCTIONS: Words = &[(
    TokenKind::Function,
    &[
        "abs",
        "array_chunk",
        "array_column",
        "array_combine",
        "array_diff",
        "array_fill",
        "array_filter",
        "array_flip",
        "array_key_exists",
        "array_keys",
        "array_map",
        "array_merge",
        "array_pop",
        "array_push",
        "array_reduce",
        "array_reverse",
        "array_search",
        "array_shift",
        "array_slice",
        "array_splice",
        "array_sum",
        "array_unique",
        "array_unshift",
        "array_values",
        "arsort",
        "asort",
        "basename",
        "call_user_func",
        "ceil",
        "chr",
        "class_exists",
        "compact",
        "copy",
        "count",
        "curl_exec",
        "curl_init",
        "date",
        "define",
        "defined",
        "dirname",
        "end",
        "error_log",
        "explode",
        "extract",
        "fclose",
        "feof",
        "fgets",
        "file",
        "file_exists",
        "file_get_contents",
        "file_put_contents",
        "filter_var",
        "floor",
        "fopen",
        "fread",
        "function_exists",
        "fwrite",
        "get_class",
        "getenv",
        "header",
        "html_entity_decode",
        "htmlspecialchars",
        "implode",
        "in_array",
        "ini_set",
        "intval",
        "is_array",
        "is_bool",
        "is_callable",
        "is_dir",
        "is_file",
        "is_float",
        "is_int",
        "is_null",
        "is_numeric",
        "is_object",
        "is_string",
        "is_subclass_of",
        "iterator_to_array",
        "join",
        "json_decode",
        "json_encode",
        "key",
        "ksort",
        "lcfirst",
        "ltrim",
        "max",
        "mb_strlen",
        "mb_substr",
        "md5",
        "method_exists",
        "microtime",
        "min",
        "mkdir",
        "mktime",
        "mysqli_connect",
        "mysqli_query",
        "next",
        "nl2br",
        "number_format",
        "ob_get_clean",
        "ob_start",
        "ord",
        "parse_str",
        "parse_url",
        "password_hash",
        "password_verify",
        "preg_match",
        "preg_match_all",
        "preg_quote",
        "preg_replace",
        "preg_split",
        "print_r",
        "printf",
        "property_exists",
        "rand",
        "random_int",
        "range",
        "realpath",
        "register_shutdown_function",
        "reset",
        "round",
        "rsort",
        "rtrim",
        "serialize",
        "session_start",
        "set_error_handler",
        "setcookie",
        "sha1",
        "shuffle",
        "sleep",
        "sort",
        "spl_autoload_register",
        "sprintf",
        "sqrt",
        "str_contains",
        "str_pad",
        "str_repeat",
        "str_replace",
        "str_split",
        "str_starts_with",
        "strcmp",
        "strip_tags",
        "strlen",
        "strpos",
        "strrev",
        "strstr",
        "strtolower",
        "strtotime",
        "strtoupper",
        "substr",
        "substr_count",
        "time",
        "trigger_error",
        "trim",
        "uasort",
        "ucfirst",
        "ucwords",
        "uksort",
        "unlink",
        "unserialize",
        "urlencode",
        "usleep",
        "usort",
        "var_dump",
        "var_export",
        "version_compare",
    ],
)];

/// Words whose condition in parentheses has rules of its own.
const CONDITIONAL: &[&str] = &["for", "foreach", "if", "switch", "while"];

/// What the source starts with.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Start {
    /// Code, unless a mark such as `<?php` comes first.
    Code,
    /// Code in the rules of another language.
    BorrowedCode,
    /// Text of another language up to a mark such as `<?php`.
    BorrowedPage,
}

/// Take a mark such as `<?php`. Returns whether there is one.
fn opening_mark(lexer: &mut Lexer<'_>) -> bool {
    if !lexer.starts_with("<?") {
        return false;
    }
    let name = lexer.rest().get(2..5);
    let has_name = name.is_some_and(|name| name.eq_ignore_ascii_case("php"));
    lexer.take(TokenKind::Keyword, if has_name { 5 } else { 2 });
    true
}

pub(super) fn run(lexer: &mut Lexer<'_>, start_of_source: Start) {
    let mut code_start = 0;
    if start_of_source == Start::BorrowedPage {
        let rest = lexer.rest();
        let mark = [rest.find("<?"), rest.find("?>")]
            .into_iter()
            .flatten()
            .min();
        lexer.take(TokenKind::Normal, mark.unwrap_or(rest.len()));
        code_start = lexer.position;
        opening_mark(lexer);
    }
    // Whether a mark such as `<?php` counts, which it does only where no code is.
    let mut is_page = start_of_source == Start::Code;
    // How many brackets are open in an attribute, with its own.
    let mut attribute = 0_usize;
    let mut attribute_start = 0;
    // Only white space and comments follow such a word.
    let mut awaits_condition = false;
    // Where the condition begins that is open, and how many parentheses are.
    let mut condition: Option<(usize, usize)> = None;
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        if is_page && character != '\n' && !lexer.starts_with("?>") {
            is_page = false;
            if opening_mark(lexer) {
                continue;
            }
        }
        if lexer.starts_with("?>") {
            if let Some((start, _)) = condition.take() {
                lexer.enclose(start);
            }
            if attribute > 0 {
                lexer.enclose(attribute_start);
                attribute = 0;
            }
            if start_of_source == Start::BorrowedPage {
                lexer.enclose(code_start);
            }
            lexer.take(TokenKind::Keyword, 2);
            lexer.enclose(start);
            if start_of_source != Start::Code {
                // Another context goes on after it.
                return lexer.take(TokenKind::Normal, lexer.rest().len());
            }
            is_page = true;
        } else if attribute == 0 && lexer.starts_with("#[") {
            attribute = 1;
            attribute_start = start;
            lexer.take(TokenKind::Attribute, 2);
        } else if attribute > 0 && matches!(character, '[' | ']') {
            attribute = if character == '[' {
                attribute + 1
            } else {
                attribute - 1
            };
            let kind = if attribute == 0 {
                TokenKind::Attribute
            } else {
                TokenKind::Normal
            };
            lexer.take(kind, 1);
            if attribute == 0 {
                lexer.enclose(attribute_start);
            }
        } else if super::doxygen::line_length(lexer.rest()) > 0 {
            let length = super::doxygen::line_length(lexer.rest());
            super::doxygen::documentation(lexer, length);
        } else if lexer.starts_with("//") || character == '#' {
            let line = &lexer.rest()[..lexer.line_length()];
            lexer.comment(line.find("?>").unwrap_or(line.len()));
        } else if super::doxygen::block_length(lexer.rest()) > 0 {
            let length = super::doxygen::block_length(lexer.rest());
            super::doxygen::documentation(lexer, length);
        } else if lexer.starts_with("/*") {
            lexer.comment(lexer.length_through(2, "*/"));
        } else if lexer.starts_with("<<<") {
            if here_document(lexer) {
                lexer.enclose(start);
            } else {
                lexer.take(TokenKind::Error, 3);
            }
        } else if matches!(character, '"' | '`') {
            lexer.take(TokenKind::String, 1);
            string(lexer, character);
            lexer.enclose(start);
        } else if character == '\'' {
            single_quoted(lexer);
            lexer.enclose(start);
        } else if character == '$' {
            let name = variable_length(lexer.rest());
            if name == 0 {
                lexer.take_span(TokenKind::Normal, |character| character == '$');
            } else {
                lexer.take(TokenKind::Variable, name);
            }
        } else if character.is_ascii_digit() || starts_fraction(lexer) {
            number(lexer);
        } else if character.is_alphabetic() || character == '_' {
            let is_word = !lexer.source[..start].ends_with(is_word_character);
            awaits_condition = is_word && CONDITIONAL.contains(&lexer.word());
            word(lexer);
            continue;
        } else if lexer.starts_with("...") {
            lexer.take(TokenKind::Normal, 3);
        } else if lexer.starts_with("->") || lexer.starts_with("=>") || lexer.starts_with("::") {
            lexer.take(TokenKind::Normal, 2);
        } else if matches!(character, ';' | ',' | ':' | '?') && !lexer.starts_with("??") {
            lexer.take(TokenKind::Other, 1);
        } else if character == '@' {
            lexer.take(TokenKind::Preprocessor, 1);
        } else if "+-*/%=<>!&|^~.?".contains(character) {
            let length = if lexer.starts_with("??") { 2 } else { 1 };
            lexer.take(TokenKind::Operator, length);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
        condition = match (character, condition) {
            ('(', Some((start, depth))) => Some((start, depth + 1)),
            ('(', None) if awaits_condition => Some((start, 1)),
            (')', Some((start, 1))) => {
                lexer.enclose(start);
                None
            }
            (')', Some((start, depth))) => Some((start, depth - 1)),
            _ => condition,
        };
        awaits_condition &= character.is_whitespace() || matches!(character, '/' | '#');
    }
    if let Some((start, _)) = condition {
        lexer.enclose(start);
    }
    if attribute > 0 {
        lexer.enclose(attribute_start);
    }
    if start_of_source == Start::BorrowedPage {
        lexer.enclose(code_start);
    }
}

fn variable_length(text: &str) -> usize {
    let dollars = text.bytes().take_while(|byte| *byte == b'$').count();
    let after = &text[dollars..];
    let name = after
        .find(|character| !is_word_character(character))
        .unwrap_or(after.len());
    if name == 0 || after.starts_with(|first: char| first.is_ascii_digit()) {
        0
    } else {
        dollars + name
    }
}

fn word(lexer: &mut Lexer<'_>) {
    let word = lexer.word();
    let before = &lexer.source[..lexer.position];
    let is_member = before.ends_with("->") || (before.ends_with("::") && word != "class");
    let is_call = lexer.next_visible(word.len()) == Some('(');
    let is_constant = word.starts_with(|first: char| first.is_ascii_uppercase())
        && !word.contains(|character: char| character.is_ascii_lowercase());
    let kind = if before.ends_with("->") || before.ends_with(is_word_character) {
        TokenKind::Normal
    } else if is_member {
        if is_constant {
            TokenKind::Constant
        } else {
            TokenKind::Normal
        }
    } else if let Some(kind) = word_kind(WORDS, word) {
        kind
    } else if is_call && word_kind(FUNCTIONS, word).is_some() {
        TokenKind::Function
    } else if is_constant {
        TokenKind::Constant
    } else {
        TokenKind::Normal
    };
    lexer.take(kind, word.len());
    if word == "function" {
        lexer.take_span(TokenKind::Normal, |character| character == ' ');
        let by_reference = lexer.starts_with("&");
        lexer.take(TokenKind::Operator, usize::from(by_reference));
        let name = lexer.word();
        let is_number = name.starts_with(|first: char| first.is_ascii_digit());
        if is_number || word_kind(WORDS, name).is_some() {
            return;
        }
        let kind = if name.starts_with("__") {
            TokenKind::BuiltIn
        } else if word_kind(FUNCTIONS, name).is_some() {
            TokenKind::Function
        } else {
            TokenKind::Normal
        };
        lexer.take(kind, name.len());
    }
}

/// Whether a fraction without a whole part starts here, which it can only after
/// a name.
fn starts_fraction(lexer: &Lexer<'_>) -> bool {
    lexer.starts_with(".")
        && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit())
        && lexer.previous().is_some_and(is_word_character)
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let word = lexer.word();
    let is_base = |prefix: [&str; 2], radix: u32| {
        let digits = (prefix.iter()).find_map(|prefix| word.strip_prefix(prefix));
        digits.is_some_and(|digits| {
            let is_digit = |digit: char| digit.is_digit(radix) || digit == '_';
            !digits.is_empty() && digits.chars().all(is_digit)
        })
    };
    if is_base(["0x", "0X"], 16)
        || is_base(["0b", "0B"], 2)
        || is_base(["0o", "0O"], 8)
        || is_base(["0"; 2], 8)
    {
        return lexer.take(TokenKind::BaseN, word.len());
    }
    let run = |start: usize| {
        start
            + rest[start..]
                .find(|character: char| !character.is_ascii_digit() && character != '_')
                .unwrap_or(rest.len() - start)
    };
    let mut end = run(0);
    let mut kind = TokenKind::Number;
    if rest[end..].starts_with('.') {
        kind = TokenKind::Float;
        end = run(end + 1);
    }
    if rest[end..].starts_with(['e', 'E']) {
        let sign = usize::from(rest[end + 1..].starts_with(['+', '-']));
        let exponent = run(end + 1 + sign);
        if exponent > end + 1 + sign {
            kind = TokenKind::Float;
            end = exponent;
        }
    }
    // What starts with a zero is no decimal number, nor is the start of a word.
    if kind == TokenKind::Number && word.len() > 1 && (rest.starts_with('0') || word.len() > end) {
        kind = TokenKind::Error;
    }
    lexer.take(kind, end);
}

fn single_quoted(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("\\'") || lexer.starts_with("\\\\") {
            lexer.take(TokenKind::SpecialChar, 2);
        } else if character == '\n' {
            lexer.take(TokenKind::Normal, 1);
        } else {
            lexer.take_char(TokenKind::String);
            if character == '\'' {
                return;
            }
        }
    }
}

/// Text with variables, up to and including `close`.
fn string(lexer: &mut Lexer<'_>, close: char) {
    while let Some(character) = lexer.peek() {
        if character == close {
            return lexer.take(TokenKind::String, 1);
        }
        text_part(lexer, character, Some(close));
    }
}

/// One part of a string that ends with `quote`, or of a here-document, which has no
/// escapes.
fn text_part(lexer: &mut Lexer<'_>, character: char, quote: Option<char>) {
    match character {
        '\\' if quote.is_some() => {
            let rest = lexer.rest();
            let digits = |start: usize, limit: usize, radix: u32| {
                rest.chars()
                    .skip(start)
                    .take(limit)
                    .take_while(|character| character.is_digit(radix))
                    .count()
            };
            let length = match lexer.peek_at(1) {
                Some('0'..='7') => 1 + digits(1, 3, 8),
                Some('x') => 2 + digits(2, 2, 16),
                Some('u') => escape_of_code_point(rest),
                Some('n' | 't' | 'r' | 'v' | 'e' | 'f' | '\\' | '$') => 2,
                Some('{') if quote == Some('"') => 2,
                next if next == quote => 2,
                _ => 0,
            };
            if length == 0 {
                lexer.take(TokenKind::String, 1);
            } else {
                lexer.take(TokenKind::SpecialChar, length);
            }
        }
        '\n' => lexer.take(TokenKind::Normal, 1),
        '{' | '$' if lexer.starts_with("{$") || lexer.starts_with("${") => {
            let line = lexer.nearby_line();
            let Some(end) = line.find('}') else {
                return lexer.take(TokenKind::String, 1);
            };
            let end = lexer.position + end;
            if character == '$' {
                lexer.take(TokenKind::Variable, 1);
                lexer.take(TokenKind::Normal, 1);
                lexer.take_span(TokenKind::Variable, is_word_character);
            } else {
                lexer.take(TokenKind::Normal, 1);
            }
            // The code has no brace, so it cannot hold such code again.
            let mut inner = lexer.inner(&lexer.source[lexer.position..end]);
            run(&mut inner, Start::BorrowedCode);
            for token in inner.tokens {
                super::super::push_token(&mut lexer.tokens, token.kind, &token.text);
            }
            lexer.position = end;
            lexer.take(TokenKind::Normal, 1);
        }
        '$' if lexer.starts_with("$$") => lexer.take(TokenKind::String, 1),
        '$' => match variable_length(lexer.rest()) {
            0 => lexer.take(TokenKind::String, 1),
            length => {
                lexer.take(TokenKind::Variable, length);
                if lexer.starts_with("->") && lexer.peek_at(2).is_some_and(char::is_alphabetic) {
                    lexer.take(TokenKind::Normal, 2);
                    lexer.take_span(TokenKind::Normal, is_word_character);
                } else if lexer.starts_with("[") {
                    subscript(lexer);
                }
            }
        },
        _ => lexer.take_char(TokenKind::String),
    }
}

/// Length of an escape such as `\u{41}`, or 0.
fn escape_of_code_point(text: &str) -> usize {
    let Some(digits) = text.strip_prefix("\\u{") else {
        return 0;
    };
    let count = digits
        .bytes()
        .take_while(|byte| byte.is_ascii_hexdigit())
        .count();
    if count > 0 && digits[count..].starts_with('}') {
        count + 4
    } else {
        0
    }
}

/// The subscript of a variable in a string: a number, a name or a variable. What
/// else follows is wrong and ends it.
fn subscript(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::Normal, 1);
    lexer.take(TokenKind::Operator, usize::from(lexer.starts_with("-")));
    match lexer.peek() {
        Some('$') => {
            let length = variable_length(lexer.rest());
            lexer.take(TokenKind::Variable, length);
        }
        Some(digit) if digit.is_ascii_digit() => {
            lexer.take_span(TokenKind::Number, |character| character.is_ascii_digit());
        }
        _ => lexer.take_span(TokenKind::String, is_word_character),
    }
    match lexer.peek() {
        Some(']') if !lexer.source[..lexer.position].ends_with('[') => {
            lexer.take(TokenKind::Normal, 1);
        }
        Some('"' | '`' | '\n') | None => {}
        _ => lexer.take_char(TokenKind::Error),
    }
}

fn here_document(lexer: &mut Lexer<'_>) -> bool {
    let line = lexer.nearby_line();
    if line.len() < lexer.line_length() {
        return false;
    }
    let after = &line[3..];
    let quote = after
        .chars()
        .next()
        .filter(|quote| matches!(quote, '\'' | '"'));
    let name = &after[usize::from(quote.is_some())..];
    let name = &name[..name
        .find(|next| !is_word_character(next))
        .unwrap_or(name.len())];
    let is_closed = quote.is_none_or(|quote| after[1 + name.len()..].starts_with(quote));
    if name.is_empty() || !is_closed {
        return false;
    }
    let is_plain = quote == Some('\'');
    let mark = 3 + name.len() + 2 * usize::from(quote.is_some());
    let edge = if is_plain {
        TokenKind::VerbatimString
    } else {
        TokenKind::SpecialString
    };
    lexer.take(edge, mark);
    lexer.take(TokenKind::String, line.len() - mark);
    while !lexer.rest().is_empty() {
        lexer.take(TokenKind::Normal, 1);
        let line = &lexer.rest()[..lexer.line_length()];
        let indent = line.len() - line.trim_start().len();
        let closes = line[indent..]
            .strip_prefix(name)
            .is_some_and(|rest| matches!(rest, "" | ";" | ","));
        if closes {
            lexer.take(edge, indent + name.len());
            lexer.take(TokenKind::Normal, lexer.line_length());
            return true;
        }
        let end = lexer.position + line.len();
        while lexer.position < end {
            match lexer.peek() {
                Some(character) if !is_plain => text_part(lexer, character, None),
                _ => lexer.take_char(TokenKind::String),
            }
        }
    }
    true
}
