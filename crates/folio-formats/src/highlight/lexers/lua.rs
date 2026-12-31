//! Lua.
use super::super::pattern::is_word;
use super::{Lexer, TokenKind, Words, word_kind};

/// Words that have a meaning of their own, except next to a dot.
/// Found by the colors Pandoc 3.14 gave to each name in the Lua files of one machine and to standard names tried by hand.
const WORDS: Words = &[
    (
        TokenKind::ControlFlow,
        &[
            "break", "do", "else", "elseif", "end", "for", "goto", "if", "repeat", "return",
            "then", "until", "while",
        ],
    ),
    (
        TokenKind::Error,
        &["__ipairs", "foreach", "foreachi", "loadstring"],
    ),
    (
        TokenKind::Function,
        &[
            "assert",
            "byte",
            "char",
            "close",
            "collectgarbage",
            "commit",
            "concat",
            "connect",
            "dofile",
            "dump",
            "error",
            "escape",
            "execute",
            "fetch",
            "files",
            "find",
            "flush",
            "format",
            "getmetatable",
            "gmatch",
            "gsub",
            "insert",
            "ipairs",
            "len",
            "lfs",
            "lines",
            "load",
            "loadfile",
            "lower",
            "match",
            "move",
            "next",
            "numrows",
            "pack",
            "packsize",
            "pairs",
            "pcall",
            "print",
            "rawequal",
            "rawget",
            "rawlen",
            "rawset",
            "read",
            "remove",
            "rep",
            "require",
            "reverse",
            "rollback",
            "seek",
            "select",
            "setmetatable",
            "setvbuf",
            "sort",
            "sub",
            "tonumber",
            "tostring",
            "type",
            "unpack",
            "upper",
            "warn",
            "write",
            "xpcall",
            "zip",
        ],
    ),
    (
        TokenKind::BuiltIn,
        &[
            "__add",
            "__band",
            "__bnot",
            "__bor",
            "__bxor",
            "__call",
            "__close",
            "__concat",
            "__div",
            "__eq",
            "__gc",
            "__idiv",
            "__index",
            "__le",
            "__len",
            "__lt",
            "__metatable",
            "__mod",
            "__mode",
            "__mul",
            "__name",
            "__newindex",
            "__pairs",
            "__pow",
            "__shl",
            "__shr",
            "__sub",
            "__tostring",
            "__unm",
        ],
    ),
    (
        TokenKind::Keyword,
        &["and", "function", "global", "in", "local", "not", "or"],
    ),
    (
        TokenKind::Variable,
        &[
            "LUA_CPATH",
            "LUA_INIT",
            "LUA_PATH",
            "_ENV",
            "_G",
            "_VERSION",
        ],
    ),
];

/// Words that keep their meaning next to a dot.
const VALUES: Words = &[
    (TokenKind::Keyword, &["false", "nil", "true"]),
    (TokenKind::Variable, &["self"]),
];

/// Members of the standard library, and what older versions of Lua had there.
const MEMBERS: Words = &[
    (
        TokenKind::Error,
        &[
            "math.atan2",
            "math.cosh",
            "math.frexp",
            "math.ldexp",
            "math.log10",
            "math.mod",
            "math.pow",
            "math.sinh",
            "math.tanh",
            "string.gfind",
            "table.foreach",
            "table.foreachi",
            "table.getn",
            "table.setn",
        ],
    ),
    (
        TokenKind::Function,
        &[
            "coroutine.close",
            "coroutine.create",
            "coroutine.isyieldable",
            "coroutine.resume",
            "coroutine.running",
            "coroutine.status",
            "coroutine.wrap",
            "coroutine.yield",
            "debug.debug",
            "debug.gethook",
            "debug.getinfo",
            "debug.getlocal",
            "debug.getmetatable",
            "debug.getregistry",
            "debug.getupvalue",
            "debug.getuservalue",
            "debug.sethook",
            "debug.setlocal",
            "debug.setmetatable",
            "debug.setupvalue",
            "debug.setuservalue",
            "debug.traceback",
            "debug.upvalueid",
            "debug.upvaluejoin",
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
            "lfs.attributes",
            "lfs.chdir",
            "lfs.currentdir",
            "lfs.dir",
            "lfs.lock",
            "lfs.mkdir",
            "lfs.rmdir",
            "lfs.touch",
            "lfs.unlock",
            "math.abs",
            "math.acos",
            "math.asin",
            "math.atan",
            "math.ceil",
            "math.cos",
            "math.deg",
            "math.exp",
            "math.floor",
            "math.fmod",
            "math.huge",
            "math.log",
            "math.max",
            "math.min",
            "math.modf",
            "math.rad",
            "math.random",
            "math.randomseed",
            "math.sin",
            "math.sqrt",
            "math.tan",
            "math.tointeger",
            "math.type",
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
            "package.loadlib",
            "package.searchpath",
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
            "string.pack",
            "string.packsize",
            "string.rep",
            "string.reverse",
            "string.sub",
            "string.unpack",
            "string.upper",
            "table.concat",
            "table.create",
            "table.insert",
            "table.move",
            "table.pack",
            "table.remove",
            "table.sort",
            "table.unpack",
            "utf8.char",
            "utf8.codepoint",
            "utf8.codes",
            "utf8.len",
            "utf8.offset",
        ],
    ),
    (
        TokenKind::Variable,
        &[
            "math.maxinteger",
            "math.mininteger",
            "math.pi",
            "package.config",
            "package.cpath",
            "package.loaded",
            "package.path",
            "package.preload",
            "package.searchers",
            "utf8.charpattern",
        ],
    ),
];

/// A block that is not closed yet.
struct Block {
    start: usize,
    is_function: bool,
}

/// Where the code stands in the names after `local`, which are names whatever
/// they mean elsewhere.
#[derive(Clone, Copy, PartialEq)]
enum LocalNames {
    /// After `local` or a comma.
    Expected,
    /// After a name, so that a comma or an attribute may follow.
    Named,
    Outside,
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut blocks: Vec<Block> = Vec::new();
    let mut names = LocalNames::Outside;
    while let Some(character) = lexer.peek() {
        let start = lexer.position;
        // Blanks and comments leave the names as they are.
        let names_before = std::mem::replace(&mut names, LocalNames::Outside);
        if matches!(character, ' ' | '\t') {
            lexer.take_span(TokenKind::Normal, |next| matches!(next, ' ' | '\t'));
            names = names_before;
        } else if lexer.starts_with("--") {
            comment(lexer);
            names = names_before;
        } else if lexer.starts_with("#!") && matches!(lexer.previous(), None | Some('\n')) {
            lexer.take(TokenKind::Comment, lexer.line_length());
            lexer.enclose(start);
        } else if let Some(length) = long_bracket(lexer.rest()) {
            lexer.take(TokenKind::VerbatimString, length);
            lexer.enclose(start);
        } else if matches!(character, '"' | '\'') {
            if !string(lexer, character) {
                after_unclosed_string(lexer);
            }
            lexer.enclose(start);
        } else if let Some(length) = number(lexer.rest()) {
            lexer.take(TokenKind::Number, length);
            lexer.take_span(TokenKind::Error, is_name_character);
        } else if is_name_character(character) {
            names = word(lexer, &mut blocks, names_before);
        } else if character == '<' && names_before == LocalNames::Named {
            attribute(lexer);
            names = names_before;
        } else if ["++", "+=", "-=", ".=", "!="]
            .iter()
            .any(|mistake| lexer.starts_with(mistake))
        {
            lexer.take(TokenKind::Error, 2);
        } else if "+-*/%^#=<>~&|:;,.()[]{}".contains(character) {
            if character == ',' && names_before == LocalNames::Named {
                names = LocalNames::Expected;
            }
            lexer.take(TokenKind::Operator, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
    if let Some(outermost) = blocks.first() {
        lexer.enclose(outermost.start);
    }
}

fn is_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Whether a word next to this character is another word than without it.
fn joins_word(neighbor: char) -> bool {
    is_name_character(neighbor) || !neighbor.is_ascii() || matches!(neighbor, '$' | '@' | '`')
}

/// Take the word at the position and tell what it means for the names of `local`.
fn word(lexer: &mut Lexer<'_>, blocks: &mut Vec<Block>, names: LocalNames) -> LocalNames {
    let rest = lexer.rest();
    let name_length = |text: &str| {
        text.find(|character| !is_name_character(character))
            .unwrap_or(text.len())
    };
    let word = &rest[..name_length(rest)];
    let previous = lexer.previous();
    let next = lexer.peek_at(word.len());
    let is_joined = previous.is_some_and(joins_word) || next.is_some_and(joins_word);
    let is_member = previous == Some('.') || next == Some('.');
    let meaning = if is_joined {
        None
    } else {
        word_kind(VALUES, word).or_else(|| word_kind(WORDS, word).filter(|_| !is_member))
    };

    let is_function = word == "function" && meaning.is_some();
    if names == LocalNames::Expected && !is_function {
        lexer.take(name_kind(word, next), word.len());
        return LocalNames::Named;
    }
    if let Some(kind) = meaning {
        let closed = match word {
            "until" => blocks.pop_if(|block| !block.is_function),
            "end" => blocks.pop(),
            _ => None,
        };
        let ends_function = closed.as_ref().is_some_and(|block| block.is_function);
        if matches!(word, "function" | "do" | "if" | "repeat") {
            blocks.push(Block {
                start: lexer.position,
                is_function,
            });
        }
        let kind = if ends_function {
            TokenKind::Keyword
        } else {
            kind
        };
        lexer.take(kind, word.len());
        if let Some(block) = closed {
            lexer.enclose(block.start);
        }
        return if word == "local" {
            LocalNames::Expected
        } else {
            LocalNames::Outside
        };
    }
    if !is_joined && previous != Some('.') && next == Some('.') {
        let length = word.len() + 1;
        let qualified = &rest[..length + name_length(&rest[length..])];
        let ends = !(rest[qualified.len()..].chars().next())
            .is_some_and(|next| next == '.' || joins_word(next));
        if let Some(kind) = word_kind(MEMBERS, qualified).filter(|_| ends) {
            lexer.take(kind, qualified.len());
            return LocalNames::Outside;
        }
    }
    let argument = rest[word.len()..].trim_start_matches([' ', '\t']);
    let is_call = ["(", "{", "\"", "'", "[[", "[="]
        .iter()
        .any(|open| argument.starts_with(open));
    let kind = if is_call {
        TokenKind::Normal
    } else {
        name_kind(word, next)
    };
    lexer.take(kind, word.len());
    LocalNames::Outside
}

/// The kind of a name that has no meaning of its own, by its letters.
fn name_kind(word: &str, next: Option<char>) -> TokenKind {
    let is_constant = !word.contains(|character: char| character.is_ascii_lowercase())
        && !next.is_some_and(is_word);
    if is_constant {
        TokenKind::Constant
    } else {
        TokenKind::Variable
    }
}

/// Take what stands between `<` and `>` after a name of `local`.
fn attribute(lexer: &mut Lexer<'_>) {
    let inner = &lexer.rest()[1..];
    let after_blanks = |text: &str| text.trim_start_matches([' ', '\t']).len();
    let name = &inner[inner.len() - after_blanks(inner)..];
    let after_name = name.trim_start_matches(is_word);
    let name = &name[..name.len() - after_name.len()];
    let end = after_blanks(after_name);
    let is_closed = after_name[after_name.len() - end..].starts_with('>');
    let kind = if is_closed && matches!(name, "const" | "close") {
        TokenKind::Attribute
    } else {
        TokenKind::Error
    };
    let length = lexer.rest().len() - end + usize::from(is_closed);
    lexer.take(kind, length);
}

/// The length of the number at the start of `text`.
fn number(text: &str) -> Option<usize> {
    let digits = |start: usize, radix: u32| {
        text[start..]
            .bytes()
            .take_while(|byte| char::from(*byte).is_digit(radix))
            .count()
    };
    // Digits with a point before, among or after them, and an exponent.
    let digits_from = |start: usize, radix: u32, exponent: [u8; 2]| {
        let mut end = start + digits(start, radix);
        let has_whole = end > start;
        if text[end..].starts_with('.') {
            let decimals = digits(end + 1, radix);
            if has_whole || decimals > 0 {
                end += 1 + decimals;
            }
        }
        if end == start {
            return None;
        }
        if (text.as_bytes().get(end)).is_some_and(|byte| exponent.contains(byte)) {
            end += 1;
            end += usize::from(text[end..].starts_with(['+', '-']));
            end += digits(end, 10);
        }
        Some(end)
    };
    let hexadecimal = if text.starts_with("0x") || text.starts_with("0X") {
        digits_from(2, 16, *b"pP")
    } else {
        None
    };
    hexadecimal.or_else(|| digits_from(0, 10, *b"eE"))
}

fn comment(lexer: &mut Lexer<'_>) {
    let start = lexer.position;
    if let Some(length) = long_bracket(&lexer.rest()[2..]) {
        lexer.comment(length + 2);
    } else if lexer.starts_with("---") || lexer.starts_with("--!") {
        let length = documentation_length(lexer.rest());
        lexer.take_marked("doxygenlua", TokenKind::Comment, &lexer.rest()[..length]);
        lexer.enclose(start);
    } else {
        lexer.comment(lexer.line_length());
    }
}

/// The length of the documentation comment at the start of `text`, with those that
/// start with `--!` on the next lines. A formula or an example goes on in them.
fn documentation_length(text: &str) -> usize {
    let mut length = text.find('\n').unwrap_or(text.len());
    loop {
        let rest = &text[length..];
        let next = rest.trim_start();
        if !next.starts_with("--!") {
            return length;
        }
        length += rest.len() - next.len() + next.find('\n').unwrap_or(next.len());
    }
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

/// Take a string. Returns whether it is closed, or goes on to the end of the code.
fn string(lexer: &mut Lexer<'_>, quote: char) -> bool {
    lexer.take(TokenKind::String, 1);
    let mut goes_on = false;
    while let Some(character) = lexer.peek() {
        let goes_on_before = std::mem::take(&mut goes_on);
        match character {
            '\n' if !goes_on_before => return false,
            '\n' => lexer.take(TokenKind::Normal, 1),
            _ if character == quote => {
                lexer.take(TokenKind::String, 1);
                return true;
            }
            '\\' => {
                let length = escape(lexer.rest());
                if length == 0 {
                    lexer.take(TokenKind::Error, 1);
                } else {
                    goes_on = length == 1 || lexer.starts_with("\\z");
                    lexer.take(TokenKind::SpecialChar, length);
                }
            }
            _ => lexer.take_span(TokenKind::String, |character| {
                character != quote && !matches!(character, '\\' | '\n')
            }),
        }
    }
    true
}

/// The length of the escape at the start of `text`, which is only the backslash
/// at the end of a line, or 0 if there is no such escape.
fn escape(text: &str) -> usize {
    let digits = |start: usize, limit: usize, radix: u32| {
        text.chars()
            .skip(start)
            .take(limit)
            .take_while(|character| character.is_digit(radix))
            .count()
    };
    match text[1..].chars().next() {
        None | Some('\n') => 1,
        Some('0'..='9') => 1 + digits(1, 3, 10),
        Some('x') if digits(2, 2, 16) == 2 => 4,
        Some('u') if text[2..].starts_with('{') => match digits(3, 6, 16) {
            0 => 0,
            count if text[3 + count..].starts_with('}') => count + 4,
            _ => 0,
        },
        Some('a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' | 'z' | '\\' | '"' | '\'' | '[' | ']') => 2,
        _ => 0,
    }
}

/// Take how the line after an unclosed string starts, which Pandoc marks as a
/// mistake unless it is a parenthesis, a comment or another string.
fn after_unclosed_string(lexer: &mut Lexer<'_>) {
    lexer.take_span(TokenKind::Normal, |character| character == '\n');
    let Some(first) = lexer.peek() else {
        return;
    };
    let rest = lexer.rest();
    if matches!(first, ' ' | '\t') {
        lexer.take_span(TokenKind::Error, |next| matches!(next, ' ' | '\t'));
    } else if first.is_ascii_alphabetic() || first == '_' {
        lexer.take_span(TokenKind::Error, is_name_character);
    } else {
        let length = rest
            .char_indices()
            .find(|(index, character)| {
                character.is_whitespace()
                    || matches!(character, '(' | ')' | '"' | '\'')
                    || ["--", "[="]
                        .iter()
                        .any(|end| rest[*index..].starts_with(end))
            })
            .map_or(rest.len(), |(index, _)| index);
        lexer.take(TokenKind::Error, length);
    }
}
