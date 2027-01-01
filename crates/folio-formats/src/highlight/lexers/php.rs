//! PHP.
use super::{Lexer, TokenKind, is_word_character};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The words that Pandoc was seen to mark, in small letters. Their case does not
/// matter, nor whether they name a member.
const WORDS: &[(TokenKind, &str)] = &[
    (TokenKind::Function, include_str!("words/php_functions.txt")),
    (TokenKind::BuiltIn, include_str!("words/php_classes.txt")),
    (TokenKind::Constant, include_str!("words/php_constants.txt")),
    // Functions that newer versions of PHP do not have or advise against.
    (TokenKind::Error, include_str!("words/php_outdated.txt")),
    (
        TokenKind::ControlFlow,
        "break case catch continue default die do else elseif endfor endforeach endif \
         endswitch endwhile exit finally for foreach goto if match return switch throw try \
         while yield",
    ),
    (
        TokenKind::Type,
        "array bool float int iterable mixed never object readonly string void",
    ),
    (
        TokenKind::Keyword,
        "__halt_compiler abstract as callable class clone const declare echo empty \
         enddeclare enum eval extends false final fn function global implements include \
         include_once instanceof insteadof interface isset list namespace new null numeric \
         parent print private protected public require require_once resource self static \
         trait true unset use var",
    ),
    (TokenKind::Operator, "and or xor"),
];

fn known_word(word: &str) -> Option<TokenKind> {
    static KINDS: OnceLock<HashMap<&str, TokenKind>> = OnceLock::new();
    let kinds = KINDS.get_or_init(|| {
        let words = WORDS
            .iter()
            .flat_map(|(kind, list)| list.split_whitespace().map(|word| (word, *kind)));
        words.collect()
    });
    kinds.get(word.to_ascii_lowercase().as_str()).copied()
}

/// Words whose condition in parentheses has rules of its own.
const CONDITIONAL: &[&str] = &["for", "foreach", "if", "switch", "while"];

/// What the source starts with.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Start {
    /// Code, unless a mark such as `<?php` comes first.
    Code,
    /// The same, where the rules of another language lead to this one.
    MovedTo,
    /// Code in the rules of another language.
    BorrowedCode,
    /// Text of another language up to a mark such as `<?php`.
    BorrowedPage,
    /// Code in a string, up to its brace, and how many strings are open around it.
    InString(usize),
}

/// How many strings with code may be open at once.
const MAX_NESTING: usize = 64;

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
    let mut is_page = matches!(start_of_source, Start::Code | Start::MovedTo);
    // How many brackets are open in an attribute, with its own.
    let mut attribute = 0_usize;
    let mut attribute_start = 0;
    // Only white space and comments follow such a word.
    let mut awaits_condition = false;
    // Where the condition begins that is open, and how many parentheses are.
    let mut condition: Option<(usize, usize)> = None;
    let nesting = match start_of_source {
        Start::InString(nesting) => nesting,
        _ => 0,
    };
    let mut braces = 0_usize;
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        if is_page && character != '\n' && !lexer.starts_with("?>") {
            is_page = false;
            if opening_mark(lexer) {
                continue;
            }
        }
        if nesting > 0 {
            match character {
                '{' if attribute == 0 => braces += 1,
                '}' if attribute == 0 && braces == 0 => {
                    lexer.take(TokenKind::Normal, 1);
                    break;
                }
                '}' if attribute == 0 => braces -= 1,
                // The string goes on with it.
                '?' if lexer.starts_with("?>") => break,
                _ => {}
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
            if here_document(lexer, nesting) {
                lexer.enclose(start);
            } else {
                lexer.take(TokenKind::Error, 3);
            }
        } else if matches!(character, '"' | '`') {
            lexer.take(TokenKind::String, 1);
            string(lexer, character, nesting);
            lexer.enclose(start);
        } else if character == '\'' {
            single_quoted(lexer);
            lexer.enclose(start);
        } else if character == '$' {
            let name = variable_length(lexer.rest());
            if name == 0 {
                let kind = if attribute > 0 {
                    TokenKind::Attribute
                } else {
                    TokenKind::Normal
                };
                lexer.take_span(kind, |character| character == '$');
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
    let previous = lexer.previous();
    let is_apart = |next: Option<char>| {
        next.is_none_or(|character| super::parts_words(character) || character == '@')
    };
    let is_constant = !previous.is_some_and(is_word_character)
        && word
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    let kind = known_word(word)
        .filter(|_| is_apart(previous) && is_apart(lexer.peek_at(word.len())))
        .or(is_constant.then_some(TokenKind::Constant))
        .unwrap_or(TokenKind::Normal);
    lexer.take(kind, word.len());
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
fn string(lexer: &mut Lexer<'_>, close: char, nesting: usize) {
    while let Some(character) = lexer.peek() {
        if character == close {
            return lexer.take(TokenKind::String, 1);
        }
        text_part(lexer, character, Some(close), nesting);
    }
}

/// One part of a string that ends with `quote`, or of a here-document, which has no
/// escapes.
fn text_part(lexer: &mut Lexer<'_>, character: char, quote: Option<char>, nesting: usize) {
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
            if nesting >= MAX_NESTING {
                return lexer.take(TokenKind::String, 1);
            }
            let has_dollar = character == '$';
            lexer.take(TokenKind::Variable, usize::from(has_dollar));
            lexer.take(TokenKind::Normal, 1);
            if first_name(lexer) {
                run(lexer, Start::InString(nesting + 1));
            }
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

/// Take the variable that code in a string starts with. Returns whether there is one;
/// if not, the string goes on after the mistake.
fn first_name(lexer: &mut Lexer<'_>) -> bool {
    loop {
        match lexer.peek() {
            Some('\n') => lexer.take(TokenKind::Normal, 1),
            Some('$') => lexer.take_span(TokenKind::Variable, |character| character == '$'),
            Some(first) if first.is_ascii_alphabetic() || first == '_' => {
                lexer.take_span(TokenKind::Variable, is_word_character);
                return true;
            }
            next => {
                if !matches!(next, Some('"' | '`')) {
                    lexer.take_char(TokenKind::Error);
                }
                return false;
            }
        }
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

fn here_document(lexer: &mut Lexer<'_>, nesting: usize) -> bool {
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
        // Code in the text can go on to other lines.
        while let Some(character) = lexer.peek().filter(|character| *character != '\n') {
            if is_plain {
                lexer.take_char(TokenKind::String);
            } else {
                text_part(lexer, character, None, nesting);
            }
        }
    }
    true
}
