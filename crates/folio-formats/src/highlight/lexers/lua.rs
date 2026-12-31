//! Lua.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (
        TokenKind::ControlFlow,
        &[
            "break", "do", "else", "elseif", "end", "for", "goto", "if", "repeat", "return",
            "then", "until", "while",
        ],
    ),
    (TokenKind::Error, &["loadstring", "math.pow"]),
    (
        TokenKind::Function,
        &[
            "assert",
            "collectgarbage",
            "coroutine.create",
            "coroutine.resume",
            "coroutine.running",
            "coroutine.status",
            "coroutine.wrap",
            "coroutine.yield",
            "debug.getinfo",
            "debug.traceback",
            "dofile",
            "error",
            "getmetatable",
            "io.close",
            "io.flush",
            "io.input",
            "io.lines",
            "io.open",
            "io.output",
            "io.popen",
            "io.read",
            "io.stderr",
            "io.stdin",
            "io.stdout",
            "io.tmpfile",
            "io.type",
            "io.write",
            "ipairs",
            "load",
            "loadfile",
            "math.abs",
            "math.acos",
            "math.asin",
            "math.atan",
            "math.ceil",
            "math.cos",
            "math.exp",
            "math.floor",
            "math.fmod",
            "math.huge",
            "math.log",
            "math.max",
            "math.min",
            "math.random",
            "math.randomseed",
            "math.sin",
            "math.sqrt",
            "math.tan",
            "math.tointeger",
            "math.type",
            "next",
            "os.clock",
            "os.date",
            "os.difftime",
            "os.execute",
            "os.exit",
            "os.getenv",
            "os.remove",
            "os.rename",
            "os.setlocale",
            "os.time",
            "os.tmpname",
            "pairs",
            "pcall",
            "print",
            "rawequal",
            "rawget",
            "rawlen",
            "rawset",
            "require",
            "select",
            "setmetatable",
            "string.byte",
            "string.char",
            "string.dump",
            "string.find",
            "string.format",
            "string.gmatch",
            "string.gsub",
            "string.len",
            "string.lower",
            "string.match",
            "string.rep",
            "string.reverse",
            "string.sub",
            "string.upper",
            "table.concat",
            "table.insert",
            "table.move",
            "table.pack",
            "table.remove",
            "table.sort",
            "table.unpack",
            "tonumber",
            "tostring",
            "type",
            "unpack",
            "utf8.char",
            "utf8.len",
            "xpcall",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "and", "false", "function", "in", "local", "nil", "not", "or", "true",
        ],
    ),
    (
        TokenKind::Variable,
        &[
            "_G", "_VERSION", "getfenv", "math.pi", "module", "self", "setfenv",
        ],
    ),
];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    // For each open block, whether a function opened it.
    let mut blocks: Vec<bool> = Vec::new();
    let mut in_declaration = false;
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        if lexer.starts_with("--") {
            let length = match long_bracket(&lexer.rest()[2..]) {
                Some(length) => length + 2,
                None => lexer.line_length(),
            };
            if lexer.starts_with("---") {
                super::doxygen::documentation(lexer, length);
            } else {
                lexer.comment(length);
            }
        } else if let Some(length) = long_bracket(lexer.rest()) {
            lexer.take(TokenKind::VerbatimString, length);
            lexer.enclose(start);
        } else if matches!(character, '"' | '\'') {
            string(lexer, character);
            lexer.enclose(start);
        } else if character.is_ascii_digit()
            || (character == '.' && lexer.peek_at(1).is_some_and(|next| next.is_ascii_digit()))
        {
            let mut previous = ' ';
            lexer.take_span(TokenKind::Number, |_| false);
            let rest = lexer.rest();
            let length = rest
                .find(|character: char| {
                    let continues = character.is_ascii_alphanumeric()
                        || character == '.'
                        || (matches!(character, '+' | '-')
                            && matches!(previous, 'e' | 'E' | 'p' | 'P'));
                    previous = character;
                    !continues
                })
                .unwrap_or(rest.len());
            lexer.take(TokenKind::Number, length);
        } else if lexer.starts_with("<const>") || lexer.starts_with("<close>") {
            lexer.take(TokenKind::Attribute, "<const>".len());
        } else if character.is_alphabetic() || character == '_' {
            word(lexer, &mut blocks, &mut in_declaration);
        } else if "+-*/%^#=<>~&|:;,.()[]{}".contains(character) {
            in_declaration &= character != '(';
            lexer.take(TokenKind::Operator, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn word(lexer: &mut Lexer<'_>, blocks: &mut Vec<bool>, in_declaration: &mut bool) {
    let mut word = lexer.word();
    let rest = lexer.rest();
    let follows_dot = matches!(lexer.previous(), Some('.' | ':'));
    if !follows_dot && rest[word.len()..].starts_with('.') {
        let length = word.len() + 1;
        let member = rest[length..]
            .find(|character| !is_word_character(character))
            .unwrap_or(rest.len() - length);
        let qualified = &rest[..length + member];
        if word_kind(WORDS, qualified).is_some() {
            word = qualified;
        }
    }
    let kind = match word {
        "function" => {
            blocks.push(true);
            *in_declaration = true;
            TokenKind::Keyword
        }
        "do" | "if" => {
            blocks.push(false);
            TokenKind::ControlFlow
        }
        "repeat" => {
            blocks.push(false);
            TokenKind::ControlFlow
        }
        "until" => {
            blocks.pop();
            TokenKind::ControlFlow
        }
        "end" => {
            if blocks.pop() == Some(true) {
                TokenKind::Keyword
            } else {
                TokenKind::ControlFlow
            }
        }
        _ => {
            let next = lexer.next_visible(word.len());
            word_kind(WORDS, word).unwrap_or(
                if matches!(next, Some('(' | '"' | '\''))
                    || (next == Some('{') && rest[word.len()..].starts_with('{'))
                {
                    TokenKind::Normal
                } else if word == "_"
                    || word.len() < 2 && word.starts_with(char::is_uppercase)
                    || word.len() > 1
                        && word.starts_with(char::is_uppercase)
                        && !word.contains(char::is_lowercase)
                {
                    TokenKind::Constant
                } else {
                    TokenKind::Variable
                },
            )
        }
    };
    lexer.take(kind, word.len());
}

/// The length of a `[[...]]` or `[=[...]=]` text at the start of `text`.
fn long_bracket(text: &str) -> Option<usize> {
    let inner = text.strip_prefix('[')?;
    let level = inner.len() - inner.trim_start_matches('=').len();
    inner[level..].strip_prefix('[')?;
    let close = format!("]{}]", "=".repeat(level));
    let start = level + 2;
    Some(
        text[start..]
            .find(&close)
            .map_or(text.len(), |index| start + index + close.len()),
    )
}

fn string(lexer: &mut Lexer<'_>, quote: char) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '\n' => return,
            _ if character == quote => return lexer.take(TokenKind::String, 1),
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
                    Some('0'..='9') => 1 + digits(1, 3, 10),
                    Some('x') => 2 + digits(2, 2, 16),
                    Some('a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' | 'z' | '\\' | '"' | '\'') => 2,
                    Some('u') => rest
                        .find('}')
                        .filter(|index| *index < 12)
                        .map_or(1, |index| index + 1),
                    _ => 0,
                };
                if length == 0 {
                    lexer.take(TokenKind::Error, 1);
                } else {
                    lexer.take(TokenKind::SpecialChar, length);
                }
            }
            _ => lexer.take_span(TokenKind::String, |character| {
                character != quote && !matches!(character, '\\' | '\n')
            }),
        }
    }
}
