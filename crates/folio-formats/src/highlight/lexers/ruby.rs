//! Ruby.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (TokenKind::Attribute, &["private", "protected", "public"]),
    (
        TokenKind::ControlFlow,
        &[
            "BEGIN", "END", "and", "begin", "break", "case", "class", "def", "defined?", "do",
            "else", "elsif", "end", "ensure", "for", "if", "in", "module", "next", "not", "or",
            "redo", "rescue", "retry", "return", "then", "unless", "until", "when", "while",
            "yield",
        ],
    ),
    (TokenKind::Constant, &["URI", "__ENCODING__"]),
    (
        TokenKind::Type,
        &[
            "Array", "Complex", "Float", "Hash", "Integer", "Rational", "String",
        ],
    ),
    (
        TokenKind::Function,
        &[
            "abort",
            "at_exit",
            "autoload",
            "binding",
            "block_given?",
            "callcc",
            "catch",
            "chomp",
            "chop",
            "eval",
            "exec",
            "exit",
            "exit!",
            "extend",
            "fail",
            "fork",
            "format",
            "gets",
            "global_variables",
            "gsub",
            "include",
            "iterator?",
            "lambda",
            "load",
            "local_variables",
            "loop",
            "open",
            "p",
            "prepend",
            "print",
            "printf",
            "proc",
            "putc",
            "puts",
            "raise",
            "rand",
            "readline",
            "readlines",
            "refine",
            "require",
            "require_relative",
            "scan",
            "select",
            "set_trace_func",
            "sleep",
            "split",
            "sprintf",
            "srand",
            "sub",
            "syscall",
            "system",
            "test",
            "throw",
            "trace_var",
            "trap",
            "untrace_var",
            "using",
            "warn",
        ],
    ),
    (TokenKind::Keyword, &["alias", "undef"]),
    (
        TokenKind::Other,
        &["attr_accessor", "attr_reader", "attr_writer"],
    ),
];
const PSEUDO_VARIABLES: &[&str] = &[
    "__FILE__",
    "__LINE__",
    "__method__",
    "false",
    "nil",
    "self",
    "super",
    "true",
];

/// Text that a `#{` interrupts, to return to at the matching brace.
#[derive(Clone, Copy)]
struct Quoted {
    close: char,
    open: Option<char>,
    kind: TokenKind,
    edge: TokenKind,
}

enum Brace {
    Code,
    Substitution(Quoted),
}

struct State {
    braces: Vec<Brace>,
    /// The next token can start an expression, so a slash starts a pattern.
    expects_operand: bool,
    /// Identifiers of here-documents whose text starts on the next line.
    here_documents: Vec<String>,
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut state = State {
        braces: Vec::new(),
        expects_operand: true,
        here_documents: Vec::new(),
    };
    while let Some(character) = lexer.peek() {
        if character == '\n' {
            lexer.take(TokenKind::Normal, 1);
            state.expects_operand = true;
            for name in std::mem::take(&mut state.here_documents) {
                here_document(lexer, &name);
            }
        } else if character.is_whitespace() {
            lexer.take_char(TokenKind::Normal);
        } else if lexer.starts_with("=begin")
            && lexer.previous().is_none_or(|character| character == '\n')
        {
            lexer.comment(lexer.length_through(0, "\n=end"));
        } else if character == '#' {
            lexer.comment(lexer.line_length());
        } else {
            token(lexer, &mut state, character);
        }
    }
}

fn token(lexer: &mut Lexer<'_>, state: &mut State, character: char) {
    let expected_operand = std::mem::replace(&mut state.expects_operand, false);
    let text = |close, open, kind, edge| Quoted {
        close,
        open,
        kind,
        edge,
    };
    match character {
        '"' => {
            lexer.take(TokenKind::String, 1);
            quoted(
                lexer,
                state,
                text('"', None, TokenKind::String, TokenKind::String),
            );
            let is_key = lexer.starts_with(":") && !lexer.starts_with("::");
            lexer.take(TokenKind::Warning, usize::from(is_key));
        }
        '`' => {
            lexer.take(TokenKind::Information, 1);
            quoted(
                lexer,
                state,
                text('`', None, TokenKind::Information, TokenKind::Information),
            );
        }
        '\'' => single_quoted(lexer),
        '/' if expected_operand && lexer.nearby_line()[1..].contains('/') => {
            lexer.take(TokenKind::SpecialString, 1);
            quoted(
                lexer,
                state,
                text(
                    '/',
                    None,
                    TokenKind::SpecialString,
                    TokenKind::SpecialString,
                ),
            );
        }
        '%' if expected_operand && percent_literal(lexer, state) => {}
        '@' => {
            let start = lexer.span(|character| character == '@');
            let name = lexer.rest()[start..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - start);
            lexer.take(TokenKind::Other, start + name);
        }
        '$' => {
            let name = lexer.rest()[1..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - 1);
            let special = lexer.rest()[1..].chars().next().map_or(0, char::len_utf8);
            lexer.take(
                TokenKind::Variable,
                1 + if name > 0 { name } else { special },
            );
        }
        ':' if lexer
            .peek_at(1)
            .is_some_and(|next| next.is_alphabetic() || next == '_')
            && lexer.previous() != Some(':') =>
        {
            let name = lexer.rest()[1..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - 1);
            let mark = usize::from(lexer.rest()[1 + name..].starts_with(['?', '!']));
            lexer.take(TokenKind::Warning, 1 + name + mark);
        }
        '.' if lexer
            .peek_at(1)
            .is_some_and(|next| next.is_alphabetic() || next == '_') =>
        {
            let name = lexer.rest()[1..]
                .find(|character| !is_word_character(character))
                .unwrap_or(lexer.rest().len() - 1);
            let after = &lexer.rest()[1 + name..];
            let mark = usize::from(after.starts_with(['?', '!']) && !after.starts_with("!="));
            lexer.take(TokenKind::Attribute, 1 + name + mark);
        }
        '0'..='9' => number(lexer),
        '?' if expected_operand
            && lexer.peek_at(1).is_some_and(|next| !next.is_whitespace())
            && !lexer.peek_at(2).is_some_and(is_word_character) =>
        {
            lexer.take(TokenKind::SpecialChar, 1);
            lexer.take_char(TokenKind::Character);
        }
        '<' if lexer.starts_with("<<") && here_document_mark(lexer, state) => {}
        '{' => {
            state.braces.push(Brace::Code);
            state.expects_operand = true;
            lexer.take(TokenKind::Operator, 1);
        }
        '}' => match state.braces.pop() {
            Some(Brace::Substitution(outer)) => {
                lexer.take(TokenKind::SpecialChar, 1);
                quoted(lexer, state, outer);
            }
            _ => lexer.take(TokenKind::Operator, 1),
        },
        '[' => {
            state.expects_operand = true;
            lexer.take(TokenKind::Keyword, 1);
        }
        ']' => lexer.take(TokenKind::Keyword, 1),
        '(' | ',' | ';' => {
            state.expects_operand = true;
            lexer.take(TokenKind::Normal, 1);
        }
        '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' | '&' | '|' | '^' | '~' | '?' | ':'
        | '.' => {
            state.expects_operand = true;
            lexer.take(TokenKind::Operator, 1);
        }
        _ if is_word_character(character) => word(lexer, state),
        _ => lexer.take_char(TokenKind::Normal),
    }
}

fn word(lexer: &mut Lexer<'_>, state: &mut State) {
    let name = lexer.word();
    let after = &lexer.rest()[name.len()..];
    let has_mark =
        after.starts_with(['?', '!']) && !after.starts_with("!=") && !after.starts_with("?.");
    let marked = &lexer.rest()[..name.len() + usize::from(has_mark)];
    if after.starts_with(':') && !after.starts_with("::") && after[1..].starts_with([' ', '\n']) {
        return lexer.take(TokenKind::Warning, name.len() + 1);
    }
    let (word, kind) = if let Some(kind) = word_kind(WORDS, marked) {
        (marked, kind)
    } else if PSEUDO_VARIABLES.contains(&name) {
        (name, TokenKind::Number)
    } else if let Some(kind) = word_kind(WORDS, name).filter(|_| !has_mark) {
        (name, kind)
    } else if name.starts_with(char::is_uppercase) {
        let is_constant = !name.contains(char::is_lowercase);
        (
            name,
            if is_constant {
                TokenKind::Constant
            } else {
                TokenKind::Type
            },
        )
    } else {
        (marked, TokenKind::Normal)
    };
    state.expects_operand = matches!(kind, TokenKind::ControlFlow | TokenKind::Function);
    lexer.take(kind, word.len());
    if word == "def" {
        lexer.take_span(TokenKind::Normal, |character| character == ' ');
        let name = lexer.word();
        if !lexer.rest()[name.len()..].starts_with('.') {
            let mark = usize::from(lexer.rest()[name.len()..].starts_with(['?', '!']));
            lexer.take(TokenKind::Normal, name.len() + mark);
        }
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
    let mut escaped = true;
    let end = lexer.rest().find(|character| {
        let ends = character == '\'' && !escaped;
        escaped = character == '\\' && !escaped;
        ends
    });
    let end = lexer.position + end.map_or(lexer.rest().len(), |index| index + 1);
    // A literal of one character counts as a character.
    let content = lexer.source[lexer.position..end].trim_matches('\'');
    let kind = if content.chars().count() == 1 {
        TokenKind::Character
    } else {
        TokenKind::VerbatimString
    };
    while lexer.position < end {
        let rest = &lexer.source[lexer.position..end];
        if rest.starts_with("\\'") || rest.starts_with("\\\\") {
            lexer.take(TokenKind::String, 2);
        } else {
            lexer.take_char(kind);
        }
    }
}

fn percent_literal(lexer: &mut Lexer<'_>, state: &mut State) -> bool {
    let rest = lexer.rest();
    let letter = rest[1..].chars().next().filter(char::is_ascii_alphabetic);
    let start = 1 + letter.map_or(0, char::len_utf8);
    let Some(open) = rest[start..].chars().next() else {
        return false;
    };
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        '|' | '!' | '/' => open,
        _ => return false,
    };
    let kind = match letter {
        Some('w' | 'i' | 'q' | 's') => TokenKind::VerbatimString,
        Some('W' | 'I' | 'Q') | None => TokenKind::String,
        Some('r') => TokenKind::SpecialString,
        Some('x') => TokenKind::Information,
        Some(_) => return false,
    };
    lexer.take(TokenKind::Other, start + open.len_utf8());
    let text = Quoted {
        close,
        open: (open != close).then_some(open),
        kind,
        edge: TokenKind::Other,
    };
    quoted(lexer, state, text);
    true
}

/// Text up to its closing mark or the start of a substitution.
fn quoted(lexer: &mut Lexer<'_>, state: &mut State, text: Quoted) {
    let mut depth = 0usize;
    let is_plain = text.kind == TokenKind::VerbatimString;
    let is_pattern = text.kind == TokenKind::SpecialString;
    while let Some(character) = lexer.peek() {
        if character == '\\' {
            let length = 1 + lexer.peek_at(1).map_or(0, char::len_utf8);
            lexer.take(
                if is_plain {
                    text.kind
                } else {
                    TokenKind::SpecialChar
                },
                length,
            );
        } else if !is_plain && lexer.starts_with("#{") {
            lexer.take(TokenKind::SpecialChar, 2);
            state.braces.push(Brace::Substitution(text));
            state.expects_operand = true;
            return;
        } else if character == text.close && depth == 0 {
            lexer.take(text.edge, character.len_utf8());
            if is_pattern {
                lexer.take_span(text.kind, |character| character.is_ascii_lowercase());
            }
            break;
        } else {
            depth += usize::from(Some(character) == text.open);
            depth -= usize::from(character == text.close);
            lexer.take_char(if character == '\n' {
                TokenKind::Normal
            } else {
                text.kind
            });
        }
    }
    state.expects_operand = false;
}

fn here_document_mark(lexer: &mut Lexer<'_>, state: &mut State) -> bool {
    let rest = &lexer.rest()[2..];
    let mark = usize::from(rest.starts_with(['~', '-']));
    let quoted = usize::from(rest[mark..].starts_with(['"', '\'']));
    let name = rest[mark + quoted..]
        .find(|character| !is_word_character(character))
        .unwrap_or(rest.len() - mark - quoted);
    let text = &rest[mark + quoted..mark + quoted + name];
    if !text.starts_with(char::is_uppercase) {
        return false;
    }
    let quote = &rest[mark..mark + quoted];
    let closes = rest[mark + quoted + name..].starts_with(quote);
    lexer.take(TokenKind::Operator, 2 + mark);
    if !closes {
        // The quote starts a string.
        return true;
    }
    state.here_documents.push(text.to_owned());
    lexer.take(TokenKind::ControlFlow, name + 2 * quoted);
    true
}

fn here_document(lexer: &mut Lexer<'_>, name: &str) {
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        if line.trim() == name {
            let indent = line.len() - line.trim_start().len();
            lexer.take(TokenKind::Documentation, indent);
            lexer.take(TokenKind::ControlFlow, line.trim().len());
            return;
        }
        let end = lexer.position + line.len();
        while lexer.position < end {
            let rest = &lexer.source[lexer.position..end];
            let substitution = (rest.starts_with("#{"))
                .then(|| super::cut(rest).find('}'))
                .flatten();
            if let Some(close) = substitution {
                lexer.take(TokenKind::SpecialChar, 2);
                let mut inner = lexer.inner(&rest[2..close]);
                run_simple(&mut inner);
                for token in inner.tokens {
                    lexer.take(token.kind, token.text.len());
                }
                lexer.take(TokenKind::SpecialChar, 1);
            } else if rest.starts_with('\\') && rest.len() > 1 {
                let length = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                lexer.take(TokenKind::SpecialChar, length);
            } else {
                lexer.take_char(TokenKind::Documentation);
            }
        }
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}

/// Tokenize one line of code that cannot start a here-document of its own.
fn run_simple(lexer: &mut Lexer<'_>) {
    let mut state = State {
        braces: Vec::new(),
        expects_operand: true,
        here_documents: Vec::new(),
    };
    while let Some(character) = lexer.peek() {
        if character.is_whitespace() {
            lexer.take_char(TokenKind::Normal);
        } else {
            token(lexer, &mut state, character);
        }
    }
}
