//! YAML.
use super::{Lexer, TokenKind};

pub(super) fn run(lexer: &mut Lexer<'_>) {
    // The brackets of open flow collections.
    let mut flow: Vec<char> = Vec::new();
    while !lexer.rest().is_empty() {
        if flow.is_empty() && lexer.previous().is_none_or(|character| character == '\n') {
            line_start(lexer);
        }
        node(lexer, &mut flow);
    }
}

fn take_line_end(lexer: &mut Lexer<'_>) {
    let at_end = lexer.peek() == Some('\n');
    lexer.take(TokenKind::Normal, usize::from(at_end));
}

fn line_start(lexer: &mut Lexer<'_>) {
    let is_marker = |mark: &str| {
        lexer
            .rest()
            .strip_prefix(mark)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\n']))
    };
    if lexer.starts_with("%") {
        lexer.take(TokenKind::Preprocessor, lexer.line_length());
    } else if is_marker("---") {
        let spaces = lexer.rest()[3..].len() - lexer.rest()[3..].trim_start_matches(' ').len();
        lexer.take(TokenKind::Preprocessor, 3 + spaces);
    } else if is_marker("...") {
        lexer.take(TokenKind::Comment, lexer.line_length());
    } else {
        lexer.take_span(TokenKind::Attribute, |character| character == ' ');
    }
}

/// Take what comes next in a line: an entry mark, a key, or a value.
fn node(lexer: &mut Lexer<'_>, flow: &mut Vec<char>) {
    let Some(character) = lexer.peek() else {
        return;
    };
    let follows_space = lexer.previous().is_none_or(char::is_whitespace);
    let starts_mark = lexer
        .peek_at(1)
        .is_none_or(|next| matches!(next, ' ' | '\n'));
    match character {
        '\n' => take_line_end(lexer),
        '#' if follows_space => lexer.comment(lexer.line_length()),
        ' ' | '\t' => {
            let spaces = lexer.span(|character| matches!(character, ' ' | '\t'));
            lexer.take(TokenKind::Attribute, spaces);
        }
        '-' | '?' | ':' if flow.is_empty() && starts_mark => {
            let spaces = lexer.rest()[1..].len() - lexer.rest()[1..].trim_start_matches(' ').len();
            lexer.take(TokenKind::Keyword, 1 + spaces);
            if character == '?' {
                let length = lexer.line_length();
                lexer.take(TokenKind::Function, length);
            }
        }
        '[' | '{' => {
            flow.push(character);
            lexer.take(TokenKind::Keyword, 1);
        }
        ']' | '}' if !flow.is_empty() => {
            flow.pop();
            lexer.take(TokenKind::Keyword, 1);
        }
        ',' if !flow.is_empty() => lexer.take(TokenKind::Keyword, 1),
        '&' | '*' | '!' => {
            let length = lexer.span(|character| {
                !character.is_whitespace() && !matches!(character, ',' | ']' | '}')
            });
            lexer.take(TokenKind::Other, length);
        }
        '|' | '>' => {
            lexer.take_span(TokenKind::Character, |character| {
                matches!(character, '|' | '>' | '+' | '-' | ' ') || character.is_ascii_digit()
            });
        }
        '%' | '@' | '`' if flow.is_empty() && character == '%' => {
            lexer.take(TokenKind::Error, 1);
        }
        _ => match key_length(lexer.nearby_line(), !flow.is_empty()) {
            Some(length) => {
                lexer.take(TokenKind::Function, length);
                lexer.take(TokenKind::Keyword, 1);
                let spaces = if flow.is_empty() {
                    0
                } else {
                    lexer.span(|character| character == ' ')
                };
                lexer.take(TokenKind::Function, spaces);
            }
            None if matches!(character, '"' | '\'') => string(lexer, character),
            None => scalar(lexer, !flow.is_empty()),
        },
    }
}

/// The length of the key that starts here, if a colon ends it.
fn key_length(rest: &str, in_flow: bool) -> Option<usize> {
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let quote = line
        .chars()
        .next()
        .filter(|first| matches!(first, '"' | '\''));
    let after_colon = |text: &str| {
        text.is_empty() || text.starts_with(' ') || (in_flow && text.starts_with([',', '}', ']']))
    };
    if let Some(quote) = quote {
        let length = quoted_length(line, quote)?;
        let colon = line[length..].trim_start().strip_prefix(':')?;
        return after_colon(colon).then(|| line.len() - colon.len() - 1);
    }
    for (index, character) in line.char_indices() {
        match character {
            ':' if after_colon(&line[index + 1..]) => return Some(index),
            '#' if line[..index].ends_with(' ') => return None,
            ',' | ']' | '}' | '[' | '{' if in_flow => return None,
            _ => {}
        }
    }
    None
}

fn quoted_length(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    let mut characters = text.char_indices().skip(1).peekable();
    while let Some((index, character)) = characters.next() {
        if escaped {
            escaped = false;
        } else if quote == '"' && character == '\\' {
            escaped = true;
        } else if character == quote {
            if quote == '\'' && characters.next_if(|(_, next)| *next == quote).is_some() {
                continue;
            }
            return Some(index + 1);
        }
    }
    None
}

fn string(lexer: &mut Lexer<'_>, quote: char) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '\\' if quote == '"' => {
                let next = lexer.peek_at(1).filter(|next| *next != '\n');
                lexer.take(TokenKind::SpecialChar, 1 + next.map_or(0, char::len_utf8));
            }
            '\'' if quote == '\'' && lexer.starts_with("''") => {
                lexer.take(TokenKind::SpecialChar, 2);
            }
            '\n' => lexer.take(TokenKind::Normal, 1),
            _ if character == quote => {
                lexer.take(TokenKind::String, 1);
                return;
            }
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

fn scalar(lexer: &mut Lexer<'_>, in_flow: bool) {
    let line = &lexer.rest()[..lexer.line_length()];
    let mut end = line.len();
    let mut separator = None;
    for (index, character) in line.char_indices() {
        match character {
            '#' if line[..index].ends_with(' ') => {
                end = index;
                break;
            }
            ',' | ']' | '}' | '[' | '{' if in_flow => {
                end = index;
                break;
            }
            ':' if separator.is_none() && line[index + 1..].starts_with(' ') => {
                separator = Some(index);
            }
            _ => {}
        }
    }
    let text = &line[..end];
    if let Some(kind) = scalar_kind(text.trim_end_matches(' ')) {
        return lexer.take(kind, text.trim_end_matches(' ').len());
    }
    if let Some(index) = separator.filter(|index| *index < end) {
        lexer.take(TokenKind::Attribute, index);
        lexer.take(TokenKind::Error, 2);
        return;
    }
    let is_commented = !in_flow && line[end..].starts_with('#');
    if is_commented {
        let words = text.trim_end_matches(' ').len();
        lexer.take(TokenKind::Attribute, words);
        lexer.take(TokenKind::Comment, end - words);
    } else {
        lexer.take(TokenKind::Attribute, end);
    }
}

fn scalar_kind(text: &str) -> Option<TokenKind> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let first = unsigned.chars().next()?;
    let lower = text.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n" | "null" | "~"
    ) {
        return Some(TokenKind::Character);
    }
    if matches!(unsigned.to_ascii_lowercase().as_str(), ".inf" | ".nan") {
        return Some(TokenKind::Float);
    }
    if !first.is_ascii_digit() && !(first == '.' && unsigned.len() > 1) {
        return None;
    }
    let bytes = text.as_bytes();
    let digits_at = |range: std::ops::Range<usize>| {
        bytes
            .get(range)
            .is_some_and(|part| part.iter().all(u8::is_ascii_digit))
    };
    if digits_at(0..4)
        && bytes.get(4) == Some(&b'-')
        && digits_at(5..7)
        && bytes.get(7) == Some(&b'-')
        && digits_at(8..10)
        && (bytes.len() == 10 || matches!(bytes[10], b'T' | b't'))
    {
        return Some(TokenKind::BaseN);
    }
    let all = |text: &str, accept: fn(char) -> bool| !text.is_empty() && text.chars().all(accept);
    for (prefix, accept) in [
        (
            "0x",
            (|c| c.is_ascii_hexdigit() || c == '_') as fn(char) -> bool,
        ),
        ("0o", |c| c.is_digit(8) || c == '_'),
        ("0b", |c| c.is_digit(2) || c == '_'),
    ] {
        if let Some(digits) = unsigned.strip_prefix(prefix) {
            return all(digits, accept).then_some(TokenKind::Number);
        }
    }
    if all(unsigned, |c| c.is_ascii_digit() || c == '_') {
        return Some(TokenKind::Number);
    }
    let is_number = unsigned.replace('_', "").parse::<f64>().is_ok();
    is_number.then_some(TokenKind::Float)
}
