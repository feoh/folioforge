//! R.
use super::{Lexer, TokenKind};

const CONTROL: &[&str] = &[
    "break", "else", "for", "function", "if", "in", "next", "repeat", "switch", "while",
];
const CONSTANTS: &[&str] = &[
    "FALSE",
    "Inf",
    "NA",
    "NA_character_",
    "NA_complex_",
    "NA_integer_",
    "NA_real_",
    "NULL",
    "NaN",
    "TRUE",
];

/// Characters that do not part words, so that no keyword and no number is next to
/// them.
const JOINING: &[char] = &['`', '"', '\'', '@', '#'];

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '.')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    // Each open parenthesis, in which `name =` names an argument, or brace.
    let mut brackets: Vec<char> = Vec::new();
    // Whether an operator came last, after which most others are errors.
    let mut after_operator = false;
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        if character.is_whitespace() {
            lexer.take_char(TokenKind::Normal);
            continue;
        }
        if character != '#' {
            let length = operator(lexer.rest());
            if length > 0 {
                let text = &lexer.rest()[..length];
                let may_follow = matches!(text, "+" | "-" | "!" | "->" | "->>") || character == '%';
                if after_operator && !may_follow {
                    lexer.take(TokenKind::Error, 1);
                } else {
                    let is_assignment = matches!(text, "=" | "<-" | "<<-" | "->" | "->>");
                    let kind = if is_assignment {
                        TokenKind::Other
                    } else {
                        TokenKind::SpecialChar
                    };
                    lexer.take(kind, length);
                }
                after_operator = true;
                continue;
            }
            after_operator = false;
        }
        match character {
            '#' if lexer.starts_with("##") => {
                let end = start + lexer.line_length();
                lexer.take_span(TokenKind::Documentation, |next| next == '#');
                while lexer.position < end {
                    lexer.comment_piece(TokenKind::Documentation, end);
                }
                lexer.enclose(start);
            }
            '#' => lexer.comment(lexer.line_length()),
            '"' | '\'' => {
                string(lexer, character);
                lexer.enclose(start);
            }
            '`' => {
                lexer.take(TokenKind::String, 1);
                while let Some(next) = lexer.peek().filter(|next| *next != '`') {
                    match next {
                        '\n' => lexer.take_char(TokenKind::Normal),
                        '\\' if escape(lexer.rest()) > 0 => {
                            lexer.take(TokenKind::SpecialChar, escape(lexer.rest()));
                        }
                        _ => lexer.take_char(TokenKind::Attribute),
                    }
                }
                let closes = lexer.starts_with("`");
                lexer.take(TokenKind::String, usize::from(closes));
                lexer.enclose(start);
            }
            '(' | '{' => {
                brackets.push(character);
                lexer.take(TokenKind::Normal, 1);
            }
            ')' | '}' => {
                let open = if character == ')' { '(' } else { '{' };
                let is_open = brackets.last() == Some(&open);
                if is_open {
                    brackets.pop();
                }
                let kind = if is_open {
                    TokenKind::Normal
                } else {
                    TokenKind::Error
                };
                lexer.take(kind, 1);
            }
            '0'..='9' | '.'
                if character != '.'
                    || lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()) =>
            {
                if lexer.previous().is_some_and(|last| JOINING.contains(&last)) {
                    lexer.take_span(TokenKind::Normal, is_name);
                } else {
                    number(lexer);
                }
            }
            // In parentheses it joins the next line.
            '\\' if brackets.last() == Some(&'(')
                && matches!(lexer.peek_at(1), Some('\n') | None) =>
            {
                lexer.take(TokenKind::SpecialChar, 1);
            }
            _ if is_name(character) => word(lexer, brackets.last() == Some(&'(')),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

/// The length of the operator at the start of `text`, or zero.
fn operator(text: &str) -> usize {
    const OPERATORS: &[&str] = &[
        "<<-", "->>", ":::", "<-", "->", ":=", "|>", "<=", ">=", "=>", "==", "!=", "&&", "||",
        "::", "**", "=", "+", "-", "*", "/", "^", "<", ">", "!", "&", "|", "~", ":", "$", "@",
    ];
    if let Some(rest) = text.strip_prefix('%') {
        return match rest.find(['%', '\n']) {
            Some(length) if rest[length..].starts_with('%') => length + 2,
            _ => 0,
        };
    }
    let operator = OPERATORS
        .iter()
        .find(|operator| text.starts_with(**operator));
    operator.map_or(0, |operator| operator.len())
}

fn word(lexer: &mut Lexer<'_>, in_call: bool) {
    let length = lexer.span(is_name);
    let word = &lexer.rest()[..length];
    let after = &lexer.rest()[length..];
    let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
    let sign = match &after[spaces..] {
        rest if rest.starts_with(":=") && !rest.starts_with(":==") => 2,
        rest if rest.starts_with('=') && !rest.starts_with("==") => 1,
        _ => 0,
    };
    if in_call && sign > 0 && word.is_ascii() {
        return lexer.take(TokenKind::Attribute, length + spaces + sign);
    }
    if after.starts_with(JOINING) {
        return lexer.take(TokenKind::Normal, length);
    }
    let is_joined = lexer.previous().is_some_and(|last| JOINING.contains(&last));
    let is_keyword = CONTROL.contains(&word) || CONSTANTS.contains(&word);
    let kind = if is_joined && is_keyword {
        TokenKind::Normal
    } else if CONTROL.contains(&word) {
        TokenKind::ControlFlow
    } else if CONSTANTS.contains(&word) {
        TokenKind::Constant
    } else if after[spaces..].starts_with('(') && word.is_ascii() {
        TokenKind::Function
    } else {
        TokenKind::Normal
    };
    lexer.take(kind, length);
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let digits = |start: usize| {
        rest.bytes()
            .skip(start)
            .take_while(u8::is_ascii_digit)
            .count()
    };
    let whole = digits(0);
    if !rest[whole..].starts_with('.') {
        lexer.take(TokenKind::Number, whole);
        let suffix = lexer.starts_with("L") || lexer.starts_with("i");
        lexer.take(TokenKind::Type, usize::from(suffix));
        return lexer.take_span(TokenKind::Normal, is_name);
    }
    let mut length = whole + 1 + digits(whole + 1);
    if rest[length..].starts_with(['e', 'E']) {
        let sign = usize::from(rest[length + 1..].starts_with(['+', '-']));
        let exponent = digits(length + 1 + sign);
        if exponent > 0 {
            length += 1 + sign + exponent;
        }
    }
    lexer.take(TokenKind::Float, length);
    lexer.take_span(TokenKind::Normal, is_name);
}

fn string(lexer: &mut Lexer<'_>, quote: char) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            _ if character == quote => return lexer.take(TokenKind::String, 1),
            '\n' => lexer.take(TokenKind::Normal, 1),
            '\\' => match escape(lexer.rest()) {
                0 => lexer.take(TokenKind::String, 1),
                length => lexer.take(TokenKind::SpecialChar, length),
            },
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

/// The length of the escape sequence at the start of `text`, or zero.
fn escape(text: &str) -> usize {
    let run = |is_digit: fn(&u8) -> bool| {
        let digits = text.bytes().skip(2);
        digits.take_while(is_digit).count()
    };
    let hexadecimal = run(u8::is_ascii_hexdigit);
    match text[1..].chars().next() {
        Some('x') if hexadecimal > 0 => 2 + hexadecimal,
        Some('0') => 2 + run(|digit| (b'0'..=b'7').contains(digit)),
        Some(next) if "abefnrtv\"'?\\".contains(next) => 2,
        _ => 0,
    }
}
