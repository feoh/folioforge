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

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '.')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    // Whether each open bracket is one in which `name =` names an argument.
    let mut brackets: Vec<bool> = Vec::new();
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        match character {
            '#' => lexer.comment(lexer.line_length()),
            '"' | '\'' => {
                string(lexer, character);
                lexer.enclose(start);
            }
            '`' => {
                lexer.take(TokenKind::String, 1);
                while let Some(next) = lexer.peek().filter(|next| *next != '`') {
                    let kind = match next {
                        '\n' => TokenKind::Normal,
                        _ => TokenKind::Attribute,
                    };
                    lexer.take_char(kind);
                }
                let closes = lexer.starts_with("`");
                lexer.take(TokenKind::String, usize::from(closes));
                lexer.enclose(start);
            }
            '(' | '[' | '{' => {
                brackets.push(character == '(');
                lexer.take(TokenKind::Normal, 1);
            }
            ')' | ']' | '}' => {
                brackets.pop();
                lexer.take(TokenKind::Normal, 1);
            }
            '%' => match lexer.rest()[1..].find(['%', '\n', ' ']) {
                Some(length) if lexer.rest()[1 + length..].starts_with('%') => {
                    lexer.take(TokenKind::SpecialChar, length + 2);
                }
                _ => lexer.take(TokenKind::Normal, 1),
            },
            '0'..='9' | '.'
                if character != '.'
                    || lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()) =>
            {
                number(lexer);
            }
            '\\' => lexer.take(TokenKind::Normal, 1),
            _ if is_name(character) => word(lexer, brackets.last() == Some(&true)),
            _ => operator(lexer, character),
        }
    }
}

fn operator(lexer: &mut Lexer<'_>, character: char) {
    for arrow in ["<<-", "->>", "<-", "->", ":="] {
        if lexer.starts_with(arrow) {
            return lexer.take(TokenKind::Other, arrow.len());
        }
    }
    for operator in ["|>", "<=", ">=", "==", "!=", "&&", "||", ":::", "::"] {
        if lexer.starts_with(operator) {
            return lexer.take(TokenKind::SpecialChar, operator.len());
        }
    }
    let kind = match character {
        '=' => TokenKind::Other,
        '+' | '-' | '*' | '/' | '^' | '<' | '>' | '!' | '&' | '|' | '~' | ':' | '$' | '@' => {
            TokenKind::SpecialChar
        }
        _ => TokenKind::Normal,
    };
    lexer.take_char(kind);
}

fn word(lexer: &mut Lexer<'_>, in_call: bool) {
    let length = lexer.span(is_name);
    let word = &lexer.rest()[..length];
    let after = &lexer.rest()[length..];
    let spaces = after.len() - after.trim_start_matches(' ').len();
    let names_argument =
        in_call && after[spaces..].starts_with('=') && !after[spaces..].starts_with("==");
    if names_argument {
        return lexer.take(TokenKind::Attribute, length + spaces + 1);
    }
    // These characters do not part words, so no keyword ends before them.
    if after.starts_with(['`', '"', '\'', '@', '#']) {
        return lexer.take(TokenKind::Normal, length);
    }
    let kind = if CONTROL.contains(&word) {
        TokenKind::ControlFlow
    } else if CONSTANTS.contains(&word) {
        TokenKind::Constant
    } else if after[spaces..].starts_with('(') {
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
}

fn string(lexer: &mut Lexer<'_>, quote: char) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            _ if character == quote => return lexer.take(TokenKind::String, 1),
            '\n' => lexer.take(TokenKind::Normal, 1),
            '\\' => match lexer.peek_at(1) {
                Some('x') => {
                    let digits = lexer
                        .rest()
                        .bytes()
                        .skip(2)
                        .take(2)
                        .take_while(u8::is_ascii_hexdigit)
                        .count();
                    lexer.take(TokenKind::SpecialChar, 2 + digits);
                }
                Some(
                    'n' | 'r' | 't' | 'b' | 'a' | 'f' | 'v' | '\\' | '"' | '\'' | '`' | '0'..='9',
                ) => lexer.take(TokenKind::SpecialChar, 2),
                _ => lexer.take(TokenKind::String, 1),
            },
            _ => lexer.take_char(TokenKind::String),
        }
    }
}
