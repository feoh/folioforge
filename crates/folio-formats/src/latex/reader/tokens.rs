//! Lexing of LaTeX source into tokens that keep their exact source text.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    /// `\name` or `\` with one other character, with the blanks after a name.
    Control,
    Word,
    Space,
    Newline,
    Symbol,
    Comment,
    /// `#1` in a macro body.
    Parameter(u8),
    /// `##1`, a parameter of a macro defined by a macro body.
    NestedParameter(u8),
}

/// A token names a range of the parser's text, which only ever grows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Token {
    pub(super) kind: Kind,
    /// Bytes of the control name after its backslash.
    name: u32,
    start: u32,
    len: u32,
}

impl Token {
    pub(super) fn text(self, source: &str) -> &str {
        &source[self.start as usize..(self.start + self.len) as usize]
    }

    /// The name of a control sequence, or an empty string.
    pub(super) fn name(self, source: &str) -> &str {
        if self.kind == Kind::Control {
            let start = self.start as usize + 1;
            &source[start..start + self.name as usize]
        } else {
            ""
        }
    }

    pub(super) fn start(self) -> usize {
        self.start as usize
    }

    pub(super) fn end(self) -> usize {
        (self.start + self.len) as usize
    }

    pub(super) fn is(self, source: &str, symbol: char) -> bool {
        self.kind == Kind::Symbol && source[self.start as usize..].starts_with(symbol)
    }

    /// `##1` in a body that is being expanded becomes `#1`.
    pub(super) fn lowered(self) -> Self {
        match self.kind {
            Kind::NestedParameter(number) => Self {
                kind: Kind::Parameter(number),
                start: self.start + 1,
                len: self.len - 1,
                ..self
            },
            _ => self,
        }
    }
}

pub(super) fn is_blank(ch: char) -> bool {
    matches!(ch, ' ' | '\t')
}

/// Split `source[start..end]` into tokens.
pub(super) fn lex(source: &str, start: usize, end: usize) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut at = start;
    let mut at_is_letter = false;
    while at < end {
        let (kind, name, len) = next(&source[at..end], at_is_letter);
        let token = Token {
            kind,
            name: name as u32,
            start: at as u32,
            len: len as u32,
        };
        match token.name(source) {
            "makeatletter" => at_is_letter = true,
            "makeatother" => at_is_letter = false,
            _ => {}
        }
        tokens.push(token);
        at += len;
    }
    tokens
}

fn run(text: &str, accept: impl Fn(char) -> bool) -> usize {
    text.find(|ch| !accept(ch)).unwrap_or(text.len())
}

fn next(rest: &str, at_is_letter: bool) -> (Kind, usize, usize) {
    let first = rest.chars().next().unwrap_or(' ');
    match first {
        '\\' => {
            let name = run(&rest[1..], |ch| {
                ch.is_ascii_alphabetic() || at_is_letter && ch == '@'
            });
            if name > 0 {
                let end = 1 + name;
                return (Kind::Control, name, end + run(&rest[end..], is_blank));
            }
            let symbol = rest[1..].chars().next().map_or(0, char::len_utf8);
            (Kind::Control, symbol, 1 + symbol)
        }
        '\n' => (Kind::Newline, 0, 1),
        '%' => (Kind::Comment, 0, run(rest, |ch| ch != '\n')),
        '#' => {
            let digit = |at: usize| {
                rest.as_bytes()
                    .get(at)
                    .filter(|byte| (b'1'..=b'9').contains(byte))
                    .map(|byte| byte - b'0')
            };
            if let Some(number) = digit(1) {
                (Kind::Parameter(number), 0, 2)
            } else if let Some(number) = digit(2).filter(|_| rest[1..].starts_with('#')) {
                (Kind::NestedParameter(number), 0, 3)
            } else {
                (Kind::Symbol, 0, 1)
            }
        }
        _ if is_blank(first) => (Kind::Space, 0, run(rest, is_blank)),
        _ if first.is_alphanumeric() => (Kind::Word, 0, run(rest, char::is_alphanumeric)),
        _ => (Kind::Symbol, 0, first.len_utf8()),
    }
}
