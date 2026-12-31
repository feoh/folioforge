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

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut in_attribute = false;
    // Only white space and comments follow such a word.
    let mut awaits_condition = false;
    // Where the condition begins that is open, and how many parentheses are.
    let mut condition: Option<(usize, usize)> = None;
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        if lexer.starts_with("<?php") || lexer.starts_with("<?=") {
            let length = if lexer.starts_with("<?=") { 3 } else { 5 };
            lexer.take(TokenKind::Keyword, length);
        } else if lexer.starts_with("?>") {
            lexer.take(TokenKind::Keyword, 2);
        } else if lexer.starts_with("#[") {
            in_attribute = true;
            lexer.take(TokenKind::Attribute, 2);
        } else if in_attribute && character == ']' {
            in_attribute = false;
            lexer.take(TokenKind::Attribute, 1);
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
        } else if lexer.starts_with("<<<") && here_document(lexer) {
            lexer.enclose(start);
        } else if matches!(character, '"' | '`') {
            lexer.take(TokenKind::String, 1);
            string(lexer, character);
            lexer.enclose(start);
        } else if character == '\'' {
            single_quoted(lexer);
            lexer.enclose(start);
        } else if character == '$' {
            let name = variable_length(lexer.rest());
            lexer.take(TokenKind::Variable, name.max(1));
        } else if character.is_ascii_digit() {
            number(lexer);
        } else if character.is_alphabetic() || character == '_' {
            awaits_condition = CONDITIONAL.contains(&lexer.word());
            word(lexer, in_attribute);
            continue;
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
}

fn variable_length(text: &str) -> usize {
    let after = &text[1..];
    let name = after
        .find(|character| !is_word_character(character))
        .unwrap_or(after.len());
    if name == 0 || after.starts_with(|first: char| first.is_ascii_digit()) {
        0
    } else {
        1 + name
    }
}

fn word(lexer: &mut Lexer<'_>, in_attribute: bool) {
    let word = lexer.word();
    let before = &lexer.source[..lexer.position];
    let is_member = before.ends_with("->") || (before.ends_with("::") && word != "class");
    let is_call = lexer.next_visible(word.len()) == Some('(');
    let is_constant = word.starts_with(|first: char| first.is_ascii_uppercase())
        && !word.contains(|character: char| character.is_ascii_lowercase());
    let kind = if in_attribute || before.ends_with("->") {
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

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let prefix = rest.as_bytes().get(1).map(u8::to_ascii_lowercase);
    if rest.starts_with('0') && matches!(prefix, Some(b'x' | b'b' | b'o' | b'0'..=b'7')) {
        return lexer.take_span(TokenKind::BaseN, |character| {
            character.is_ascii_alphanumeric() || character == '_'
        });
    }
    let run = |start: usize| {
        start
            + rest[start..]
                .find(|character: char| !character.is_ascii_digit() && character != '_')
                .unwrap_or(rest.len() - start)
    };
    let mut end = run(0);
    let mut kind = TokenKind::Number;
    if rest[end..].starts_with('.')
        && rest[end + 1..].starts_with(|next: char| next.is_ascii_digit())
    {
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
        text_part(lexer, character);
    }
}

fn text_part(lexer: &mut Lexer<'_>, character: char) {
    match character {
        '\\' => {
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
                Some('u') => rest
                    .find('}')
                    .filter(|index| *index < 12)
                    .map_or(0, |index| index + 1),
                Some('n' | 't' | 'r' | 'v' | 'e' | 'f' | '\\' | '$' | '"' | '`') => 2,
                _ => 0,
            };
            if length == 0 {
                lexer.take(TokenKind::String, 1);
            } else {
                lexer.take(TokenKind::SpecialChar, length);
            }
        }
        '\n' => lexer.take(TokenKind::Normal, 1),
        '{' if lexer.peek_at(1) == Some('$') => {
            let line = lexer.nearby_line();
            let Some(end) = line.find('}') else {
                return lexer.take(TokenKind::String, 1);
            };
            let end = lexer.position + end;
            lexer.take(TokenKind::Normal, 1);
            while lexer.position < end {
                expression_part(lexer);
            }
            lexer.take(TokenKind::Normal, 1);
        }
        '$' => match variable_length(lexer.rest()) {
            0 => lexer.take(TokenKind::String, 1),
            length => {
                lexer.take(TokenKind::Variable, length);
                if lexer.starts_with("->") && lexer.peek_at(2).is_some_and(char::is_alphabetic) {
                    lexer.take(TokenKind::Normal, 2);
                    lexer.take_span(TokenKind::Normal, is_word_character);
                } else if lexer.starts_with("[") && lexer.nearby_line().contains(']') {
                    let end = lexer.position + lexer.length_through(1, "]");
                    while lexer.position < end {
                        expression_part(lexer);
                    }
                }
            }
        },
        _ => lexer.take_char(TokenKind::String),
    }
}

/// One token of the simple expressions that strings can contain.
fn expression_part(lexer: &mut Lexer<'_>) {
    match lexer.peek() {
        Some('$') => {
            let length = variable_length(lexer.rest()).max(1);
            lexer.take(TokenKind::Variable, length);
        }
        Some('\'') => {
            let line = lexer.nearby_line();
            let length = line[1..].find('\'').map_or(1, |index| index + 2);
            lexer.take(TokenKind::String, length);
        }
        Some(character) if character.is_ascii_digit() => {
            lexer.take_span(TokenKind::Number, |character| character.is_ascii_digit());
        }
        _ => lexer.take_char(TokenKind::Normal),
    }
}

fn here_document(lexer: &mut Lexer<'_>) -> bool {
    let line = lexer.nearby_line();
    if line.len() < lexer.line_length() {
        return false;
    }
    let mark = line[3..].trim();
    let name = mark.trim_matches(['\'', '"']).to_owned();
    if name.is_empty() || !name.chars().all(is_word_character) {
        return false;
    }
    let is_plain = mark.starts_with('\'');
    let edge = if is_plain {
        TokenKind::VerbatimString
    } else {
        TokenKind::SpecialString
    };
    lexer.take(edge, line.len());
    while !lexer.rest().is_empty() {
        lexer.take(TokenKind::Normal, 1);
        let line = &lexer.rest()[..lexer.line_length()];
        let indent = line.len() - line.trim_start().len();
        let closes = line[indent..]
            .strip_prefix(name.as_str())
            .is_some_and(|rest| !rest.starts_with(is_word_character));
        if closes {
            lexer.take(edge, indent + name.len());
            let ends_statement = lexer.starts_with(";");
            lexer.take(TokenKind::Normal, usize::from(ends_statement));
            return true;
        }
        let end = lexer.position + line.len();
        while lexer.position < end {
            match lexer.peek() {
                Some(character) if !is_plain => text_part(lexer, character),
                _ => lexer.take_char(TokenKind::String),
            }
        }
    }
    true
}
