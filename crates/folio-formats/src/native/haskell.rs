//! Lexemes and untyped values of Haskell's derived `Read` syntax.
//!
//! Pandoc's native reader is `read` on the pandoc-types data types. This
//! module reproduces the parts of GHC's `Text.Read.Lex` lexer that those types
//! use (identifiers, punctuation, symbols, numbers, character and string
//! literals with every escape form) and parses the token stream into an
//! untyped [`Value`] tree. The tree records only the shapes that `Read`
//! distinguishes: constructor applications, record construction, lists,
//! tuples and literals. Parentheses are transparent, so `((x))` is `x`, but a
//! constructor application can only be an argument when it is parenthesized,
//! matching the precedence rules of derived `Read` instances.
//!
//! Nothing here evaluates Haskell; the input is treated purely as data.

use std::fmt;

/// A 1-based line and column (in characters) in the normalized source.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Pos {
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}", self.line, self.column)
    }
}

/// A failure to lex, parse or convert, at a source position.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ParseError {
    pub pos: Pos,
    pub message: String,
}

impl ParseError {
    pub(super) fn new(pos: Pos, message: impl Into<String>) -> Self {
        Self {
            pos,
            message: message.into(),
        }
    }
}

/// A numeric lexeme as written: radix, digits and optional decimal parts.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NumberLexeme {
    pub radix: u32,
    pub integer: String,
    /// Digits after `.`; only for radix 10.
    pub fraction: Option<String>,
    /// Signed exponent digits after `e`/`E`; only for radix 10.
    pub exponent: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Ident(String),
    /// One of `( ) [ ] { } , ;` and backquote.
    Punc(char),
    /// A maximal run of ASCII symbol characters, such as `-` or `=`.
    Symbol(String),
    Str(String),
    Char(char),
    Number(NumberLexeme),
}

impl Token {
    fn describe(&self) -> String {
        match self {
            Self::Ident(name) => format!("identifier {name:?}"),
            Self::Punc(c) => format!("{c:?}"),
            Self::Symbol(s) => format!("symbol {s:?}"),
            Self::Str(_) => "string literal".to_owned(),
            Self::Char(_) => "character literal".to_owned(),
            Self::Number(_) => "number".to_owned(),
        }
    }
}

/// Haskell's `isSpace`: ASCII whitespace, U+00A0 and category Zs.
pub(super) fn is_haskell_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

fn is_symbol_char(c: char) -> bool {
    "!@#$%&*+./<=>?\\^|:-~".contains(c)
}

/// Names of `\NUL`-style ASCII escapes. `SOH` precedes `SO` so the longer
/// name wins, as the Haskell report requires.
const ASCII_ESCAPES: &[(&str, u32)] = &[
    ("NUL", 0x00),
    ("SOH", 0x01),
    ("STX", 0x02),
    ("ETX", 0x03),
    ("EOT", 0x04),
    ("ENQ", 0x05),
    ("ACK", 0x06),
    ("BEL", 0x07),
    ("BS", 0x08),
    ("HT", 0x09),
    ("LF", 0x0a),
    ("VT", 0x0b),
    ("FF", 0x0c),
    ("CR", 0x0d),
    ("SO", 0x0e),
    ("SI", 0x0f),
    ("DLE", 0x10),
    ("DC1", 0x11),
    ("DC2", 0x12),
    ("DC3", 0x13),
    ("DC4", 0x14),
    ("NAK", 0x15),
    ("SYN", 0x16),
    ("ETB", 0x17),
    ("CAN", 0x18),
    ("EM", 0x19),
    ("SUB", 0x1a),
    ("ESC", 0x1b),
    ("FS", 0x1c),
    ("GS", 0x1d),
    ("RS", 0x1e),
    ("US", 0x1f),
    ("SP", 0x20),
    ("DEL", 0x7f),
];

struct Lexer<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    pos: Pos,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            chars: source.chars().peekable(),
            pos: Pos { line: 1, column: 1 },
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.chars.peek().copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.next()?;
        if c == '\n' {
            self.pos.line += 1;
            self.pos.column = 1;
        } else {
            self.pos.column += 1;
        }
        Some(c)
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(is_haskell_space) {
            self.bump();
        }
    }

    fn tokens(mut self) -> Result<(Vec<(Pos, Token)>, Pos), ParseError> {
        let mut tokens = Vec::new();
        loop {
            self.skip_spaces();
            let start = self.pos;
            let Some(c) = self.peek() else {
                return Ok((tokens, start));
            };
            let token = match c {
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '`' => {
                    self.bump();
                    Token::Punc(c)
                }
                '"' => self.string()?,
                '\'' => self.char_literal()?,
                '0'..='9' => Token::Number(self.number()),
                c if c.is_alphabetic() || c == '_' => {
                    let mut name = String::new();
                    while let Some(c) = self
                        .peek()
                        .filter(|&c| c.is_alphanumeric() || c == '_' || c == '\'')
                    {
                        name.push(c);
                        self.bump();
                    }
                    Token::Ident(name)
                }
                c if is_symbol_char(c) => {
                    let mut symbol = String::new();
                    while let Some(c) = self.peek().filter(|&c| is_symbol_char(c)) {
                        symbol.push(c);
                        self.bump();
                    }
                    Token::Symbol(symbol)
                }
                _ => {
                    return Err(ParseError::new(
                        start,
                        format!("unexpected character {c:?}"),
                    ));
                }
            };
            tokens.push((start, token));
        }
    }

    fn digits(&mut self, radix: u32) -> String {
        let mut digits = String::new();
        while let Some(c) = self.peek().filter(|c| c.is_digit(radix)) {
            digits.push(c);
            self.bump();
        }
        digits
    }

    /// `0o`/`0x` literals, else decimal digits with optional fraction and
    /// exponent. A `.` or `e` that is not followed by digits ends the number.
    fn number(&mut self) -> NumberLexeme {
        let mut ahead = self.chars.clone();
        if ahead.next() == Some('0') {
            let radix = match ahead.next() {
                Some('o' | 'O') => 8,
                Some('x' | 'X') => 16,
                _ => 0,
            };
            if radix != 0 && ahead.next().is_some_and(|c| c.is_digit(radix)) {
                self.bump();
                self.bump();
                return NumberLexeme {
                    radix,
                    integer: self.digits(radix),
                    fraction: None,
                    exponent: None,
                };
            }
        }
        let integer = self.digits(10);
        let mut ahead = self.chars.clone();
        let fraction =
            if ahead.next() == Some('.') && ahead.next().is_some_and(|c| c.is_ascii_digit()) {
                self.bump();
                Some(self.digits(10))
            } else {
                None
            };
        let mut ahead = self.chars.clone();
        let exponent = match (ahead.next(), ahead.next(), ahead.next()) {
            (Some('e' | 'E'), Some(d), _) if d.is_ascii_digit() => {
                self.bump();
                Some(self.digits(10))
            }
            (Some('e' | 'E'), Some(sign @ ('+' | '-')), Some(d)) if d.is_ascii_digit() => {
                self.bump();
                self.bump();
                let digits = self.digits(10);
                Some(if sign == '-' {
                    format!("-{digits}")
                } else {
                    digits
                })
            }
            _ => None,
        };
        NumberLexeme {
            radix: 10,
            integer,
            fraction,
            exponent,
        }
    }

    fn string(&mut self) -> Result<Token, ParseError> {
        let start = self.pos;
        self.bump();
        let mut text = String::new();
        loop {
            let here = self.pos;
            match self.bump() {
                None => {
                    return Err(ParseError::new(start, "unterminated string literal"));
                }
                Some('"') => return Ok(Token::Str(text)),
                Some('\\') => match self.peek() {
                    Some('&') => {
                        self.bump();
                    }
                    Some(c) if is_haskell_space(c) => {
                        self.skip_spaces();
                        if self.bump() != Some('\\') {
                            return Err(ParseError::new(
                                here,
                                "string gap must end with a backslash",
                            ));
                        }
                    }
                    _ => text.push(self.escape(here)?),
                },
                Some(c) => text.push(c),
            }
        }
    }

    fn char_literal(&mut self) -> Result<Token, ParseError> {
        let start = self.pos;
        self.bump();
        let here = self.pos;
        let c = match self.bump() {
            Some('\\') => self.escape(here)?,
            Some(c) if c != '\'' => c,
            _ => return Err(ParseError::new(start, "invalid character literal")),
        };
        if self.bump() != Some('\'') {
            return Err(ParseError::new(start, "unterminated character literal"));
        }
        Ok(Token::Char(c))
    }

    /// The escape after a backslash (`lexEsc` in `Text.Read.Lex`).
    fn escape(&mut self, at: Pos) -> Result<char, ParseError> {
        let invalid = || ParseError::new(at, "invalid escape sequence");
        let simple = match self.peek() {
            Some('a') => Some('\u{7}'),
            Some('b') => Some('\u{8}'),
            Some('f') => Some('\u{c}'),
            Some('n') => Some('\n'),
            Some('r') => Some('\r'),
            Some('t') => Some('\t'),
            Some('v') => Some('\u{b}'),
            Some(c @ ('\\' | '"' | '\'')) => Some(c),
            _ => None,
        };
        if let Some(c) = simple {
            self.bump();
            return Ok(c);
        }
        let radix = match self.peek() {
            Some('o' | 'O') => 8,
            Some('x' | 'X') => 16,
            Some(c) if c.is_ascii_digit() => 10,
            _ => 0,
        };
        if radix != 0 {
            if radix != 10 {
                self.bump();
            }
            let digits = self.digits(radix);
            if digits.is_empty() {
                return Err(invalid());
            }
            let mut value: u32 = 0;
            for digit in digits.chars() {
                value = value
                    .checked_mul(radix)
                    .and_then(|v| v.checked_add(digit.to_digit(radix).unwrap_or(0)))
                    .filter(|&v| v <= 0x10_ffff)
                    .ok_or_else(|| ParseError::new(at, "character escape out of range"))?;
            }
            return Ok(text_char(value));
        }
        if self.peek() == Some('^') {
            self.bump();
            return match self.bump() {
                Some(c @ ('@'..='_')) => Ok(text_char(c as u32 - 0x40)),
                _ => Err(invalid()),
            };
        }
        let rest: String = self.chars.clone().take(3).collect();
        for (name, value) in ASCII_ESCAPES {
            if rest.starts_with(name) {
                for _ in 0..name.len() {
                    self.bump();
                }
                return Ok(text_char(*value));
            }
        }
        Err(invalid())
    }
}

/// Convert a Haskell `Char` code point as `Data.Text.pack` does: surrogate
/// code points become U+FFFD.
fn text_char(value: u32) -> char {
    char::from_u32(value).unwrap_or('\u{fffd}')
}

/// An untyped value in derived-`Read` syntax.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    /// A constructor or function name applied to zero or more arguments.
    App {
        name: String,
        args: Vec<Value>,
        pos: Pos,
    },
    /// Record construction: `Name { field = value, ... }`.
    Record {
        name: String,
        fields: Vec<(String, Value)>,
        pos: Pos,
    },
    List(Vec<Value>, Pos),
    /// A tuple of two or more components.
    Tuple(Vec<Value>, Pos),
    Str(String, Pos),
    Char(char, Pos),
    Number {
        negative: bool,
        lexeme: NumberLexeme,
        pos: Pos,
    },
}

impl Value {
    pub(super) fn pos(&self) -> Pos {
        match self {
            Self::App { pos, .. }
            | Self::Record { pos, .. }
            | Self::List(_, pos)
            | Self::Tuple(_, pos)
            | Self::Str(_, pos)
            | Self::Char(_, pos)
            | Self::Number { pos, .. } => *pos,
        }
    }
}

struct Parser {
    tokens: Vec<(Pos, Token)>,
    index: usize,
    end: Pos,
    depth: usize,
    max_depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index).map(|(_, token)| token)
    }

    fn pos(&self) -> Pos {
        self.tokens
            .get(self.index)
            .map_or(self.end, |(pos, _)| *pos)
    }

    fn unexpected(&self, expected: &str) -> ParseError {
        let found = self
            .peek()
            .map_or_else(|| "end of input".to_owned(), Token::describe);
        ParseError::new(self.pos(), format!("expected {expected}, found {found}"))
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > self.max_depth {
            Err(ParseError::new(
                self.pos(),
                format!("nesting limit {} exceeded", self.max_depth),
            ))
        } else {
            Ok(())
        }
    }

    fn starts_atom(&self) -> bool {
        matches!(
            self.peek(),
            Some(
                Token::Punc('(' | '[')
                    | Token::Str(_)
                    | Token::Char(_)
                    | Token::Number(_)
                    | Token::Ident(_)
            )
        ) || matches!(self.peek(), Some(Token::Symbol(s)) if s == "-")
    }

    /// Parse one value at precedence 0. Open brackets are kept on an explicit
    /// stack instead of the call stack, so deeply nested input cannot
    /// exhaust the thread's stack here.
    fn value(&mut self) -> Result<Value, ParseError> {
        let mut stack: Vec<Frame> = Vec::new();
        let mut application = true;
        loop {
            let mut value = match self.start(&mut stack, application)? {
                Started::Value(value) => value,
                Started::Opened { application: next } => {
                    application = next;
                    continue;
                }
            };
            // Hand the finished value to the innermost open frame, closing
            // frames until one expects another value.
            loop {
                let Some(frame) = stack.last_mut() else {
                    return Ok(value);
                };
                match frame {
                    Frame::App { args, .. } => {
                        args.push(value);
                        if self.starts_atom() {
                            application = false;
                            break;
                        }
                    }
                    Frame::List { items, .. } | Frame::Paren { items, .. } => {
                        items.push(value);
                        if self.peek() == Some(&Token::Punc(',')) {
                            self.index += 1;
                            application = true;
                            break;
                        }
                    }
                    Frame::Record { fields, field, .. } => {
                        fields.push((std::mem::take(field), value));
                        if self.peek() == Some(&Token::Punc(',')) {
                            self.index += 1;
                            *field = self.field_name()?;
                            application = true;
                            break;
                        }
                    }
                }
                let Some(frame) = stack.pop() else {
                    unreachable!("the frame was just inspected");
                };
                value = self.close(frame)?;
            }
        }
    }

    /// Begin a value: return it when it is a single token or empty brackets,
    /// otherwise open a frame for its remaining parts. In atom position
    /// (`application == false`) a name takes no arguments, as in derived
    /// `Read` where constructor arguments are read at precedence 11.
    fn start(&mut self, stack: &mut Vec<Frame>, application: bool) -> Result<Started, ParseError> {
        if !self.starts_atom() {
            return Err(self.unexpected("a value"));
        }
        let (pos, token) = self.tokens[self.index].clone();
        self.index += 1;
        let value = match token {
            Token::Ident(name) => {
                if self.peek() == Some(&Token::Punc('{')) {
                    self.index += 1;
                    self.enter()?;
                    if self.peek() == Some(&Token::Punc('}')) {
                        self.index += 1;
                        self.depth -= 1;
                        Value::Record {
                            name,
                            fields: Vec::new(),
                            pos,
                        }
                    } else {
                        let field = self.field_name()?;
                        stack.push(Frame::Record {
                            name,
                            fields: Vec::new(),
                            field,
                            pos,
                        });
                        return Ok(Started::Opened { application: true });
                    }
                } else if application && self.starts_atom() {
                    stack.push(Frame::App {
                        name,
                        args: Vec::new(),
                        pos,
                    });
                    return Ok(Started::Opened { application: false });
                } else {
                    Value::App {
                        name,
                        args: Vec::new(),
                        pos,
                    }
                }
            }
            Token::Str(text) => Value::Str(text, pos),
            Token::Char(c) => Value::Char(c, pos),
            Token::Number(lexeme) => Value::Number {
                negative: false,
                lexeme,
                pos,
            },
            // `starts_atom` admits only the symbol `-`, which must precede
            // a number.
            Token::Symbol(_) => match self.peek() {
                Some(Token::Number(lexeme)) => {
                    let lexeme = lexeme.clone();
                    self.index += 1;
                    Value::Number {
                        negative: true,
                        lexeme,
                        pos,
                    }
                }
                _ => return Err(self.unexpected("a number after '-'")),
            },
            Token::Punc('[') => {
                self.enter()?;
                if self.peek() == Some(&Token::Punc(']')) {
                    self.index += 1;
                    self.depth -= 1;
                    Value::List(Vec::new(), pos)
                } else {
                    stack.push(Frame::List {
                        items: Vec::new(),
                        pos,
                    });
                    return Ok(Started::Opened { application: true });
                }
            }
            // `starts_atom` admits no other punctuation than `(` here.
            Token::Punc(_) => {
                self.enter()?;
                stack.push(Frame::Paren {
                    items: Vec::new(),
                    pos,
                });
                return Ok(Started::Opened { application: true });
            }
        };
        Ok(Started::Value(value))
    }

    /// Finish a frame whose last part has been parsed.
    fn close(&mut self, frame: Frame) -> Result<Value, ParseError> {
        let closing = match &frame {
            Frame::App { .. } => None,
            Frame::List { .. } => Some((']', "',' or ']'")),
            Frame::Paren { .. } => Some((')', "',' or ')'")),
            Frame::Record { .. } => Some(('}', "',' or '}'")),
        };
        if let Some((punc, expected)) = closing {
            if self.peek() != Some(&Token::Punc(punc)) {
                return Err(self.unexpected(expected));
            }
            self.index += 1;
            self.depth -= 1;
        }
        Ok(match frame {
            Frame::App { name, args, pos } => Value::App { name, args, pos },
            Frame::List { items, pos } => Value::List(items, pos),
            Frame::Paren { mut items, pos } => {
                if items.len() == 1 {
                    items.remove(0)
                } else {
                    Value::Tuple(items, pos)
                }
            }
            Frame::Record {
                name, fields, pos, ..
            } => Value::Record { name, fields, pos },
        })
    }

    /// A record field name and its `=`.
    fn field_name(&mut self) -> Result<String, ParseError> {
        let Some(Token::Ident(name)) = self.peek() else {
            return Err(self.unexpected("a field name"));
        };
        let name = name.clone();
        self.index += 1;
        match self.peek() {
            Some(Token::Symbol(s)) if s == "=" => {
                self.index += 1;
                Ok(name)
            }
            _ => Err(self.unexpected("'='")),
        }
    }
}

/// A partially parsed value whose remaining parts are still to come.
enum Frame {
    /// `name arg ...`; more atoms may follow as arguments.
    App {
        name: String,
        args: Vec<Value>,
        pos: Pos,
    },
    List {
        items: Vec<Value>,
        pos: Pos,
    },
    /// A parenthesized value or a tuple.
    Paren {
        items: Vec<Value>,
        pos: Pos,
    },
    /// A record; `field` names the value being parsed.
    Record {
        name: String,
        fields: Vec<(String, Value)>,
        field: String,
        pos: Pos,
    },
}

enum Started {
    Value(Value),
    /// A frame was opened; `application` tells whether its next part may be
    /// an unparenthesized application.
    Opened {
        application: bool,
    },
}

/// The text of a single string literal.
pub(super) fn string_literal(source: &str) -> Option<String> {
    let (mut tokens, _) = Lexer::new(source).tokens().ok()?;
    match (tokens.pop(), tokens.is_empty()) {
        (Some((_, Token::Str(text))), true) => Some(text),
        _ => None,
    }
}

/// Parse a complete source into one value; only whitespace may follow it.
/// Brackets, parentheses and braces may nest at most `max_depth` levels.
pub(super) fn parse(source: &str, max_depth: usize) -> Result<Value, ParseError> {
    let (tokens, end) = Lexer::new(source).tokens()?;
    let mut parser = Parser {
        tokens,
        index: 0,
        end,
        depth: 0,
        max_depth,
    };
    let value = parser.value()?;
    if parser.peek().is_some() {
        return Err(parser.unexpected("end of input"));
    }
    Ok(value)
}
