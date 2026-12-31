//! Perl.
use super::{Lexer, TokenKind, Words, is_word_character, word_kind};

const WORDS: Words = &[
    (
        TokenKind::ControlFlow,
        &[
            "continue", "default", "each", "else", "elsif", "for", "foreach", "given", "if",
            "last", "next", "redo", "return", "unless", "until", "when", "while",
        ],
    ),
    (
        TokenKind::Function,
        &[
            "abs",
            "accept",
            "alarm",
            "atan2",
            "bind",
            "binmode",
            "bless",
            "caller",
            "chdir",
            "chmod",
            "chomp",
            "chop",
            "chown",
            "chr",
            "chroot",
            "close",
            "closedir",
            "connect",
            "cos",
            "crypt",
            "dbmclose",
            "dbmopen",
            "defined",
            "delete",
            "die",
            "dump",
            "endgrent",
            "eof",
            "eval",
            "exec",
            "exists",
            "exit",
            "exp",
            "fcntl",
            "fileno",
            "flock",
            "fork",
            "format",
            "formline",
            "getc",
            "getlogin",
            "glob",
            "gmtime",
            "goto",
            "grep",
            "hex",
            "import",
            "index",
            "int",
            "ioctl",
            "join",
            "keys",
            "kill",
            "lc",
            "lcfirst",
            "length",
            "link",
            "listen",
            "localtime",
            "lock",
            "log",
            "lstat",
            "map",
            "mkdir",
            "no",
            "oct",
            "open",
            "opendir",
            "ord",
            "pack",
            "pipe",
            "pop",
            "pos",
            "print",
            "printf",
            "prototype",
            "push",
            "quotemeta",
            "rand",
            "read",
            "readdir",
            "readline",
            "readlink",
            "ref",
            "rename",
            "require",
            "reset",
            "reverse",
            "rewinddir",
            "rindex",
            "rmdir",
            "say",
            "scalar",
            "seek",
            "seekdir",
            "select",
            "shift",
            "sin",
            "sleep",
            "socket",
            "sort",
            "splice",
            "split",
            "sprintf",
            "sqrt",
            "srand",
            "stat",
            "study",
            "substr",
            "symlink",
            "syscall",
            "sysread",
            "system",
            "syswrite",
            "tell",
            "telldir",
            "tie",
            "time",
            "times",
            "truncate",
            "uc",
            "ucfirst",
            "umask",
            "undef",
            "unlink",
            "unpack",
            "unshift",
            "untie",
            "use",
            "utime",
            "values",
            "vec",
            "wait",
            "waitpid",
            "wantarray",
            "warn",
            "write",
        ],
    ),
    (
        TokenKind::Keyword,
        &[
            "BEGIN",
            "END",
            "__DATA__",
            "__END__",
            "__FILE__",
            "__LINE__",
            "__PACKAGE__",
            "constant",
            "do",
            "integer",
            "local",
            "my",
            "our",
            "package",
            "state",
            "strict",
            "sub",
            "utf8",
            "vars",
            "warnings",
        ],
    ),
    (
        TokenKind::Other,
        &[
            "and", "cmp", "eq", "ge", "gt", "le", "lt", "ne", "not", "or", "xor",
        ],
    ),
];

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut expects_operand = true;
    let mut here_documents: Vec<(String, bool)> = Vec::new();
    if lexer.starts_with("#!") {
        lexer.take(TokenKind::Keyword, lexer.line_length());
    }
    while let Some(character) = lexer.peek() {
        if character == '\n' {
            lexer.take(TokenKind::Normal, 1);
            for (name, interpolates) in std::mem::take(&mut here_documents) {
                here_document(lexer, &name, interpolates);
            }
            if lexer.starts_with("=") && lexer.peek_at(1).is_some_and(char::is_alphabetic) {
                documentation(lexer);
            }
            continue;
        }
        if character.is_whitespace() {
            lexer.take_char(TokenKind::Normal);
            continue;
        }
        let operand = std::mem::replace(&mut expects_operand, false);
        match character {
            '#' => lexer.comment(lexer.line_length()),
            '$' | '@' | '%' if variable(lexer, operand) => {}
            '"' => {
                lexer.take(TokenKind::Other, 1);
                interpolated(lexer, '"', None, TokenKind::String);
            }
            '`' => {
                lexer.take(TokenKind::Other, 1);
                interpolated(lexer, '`', None, TokenKind::String);
            }
            '\'' => {
                lexer.take(TokenKind::Other, 1);
                plain(lexer, '\'', None);
            }
            '/' if operand && lexer.nearby_line()[1..].contains('/') => {
                lexer.take(TokenKind::Other, 1);
                pattern(lexer, '/', None);
            }
            '<' if operand && lexer.starts_with("<<") => {
                let rest = &lexer.rest()[2..lexer.line_length()];
                let bare = rest.trim_start_matches('~');
                let tilde = rest.len() - bare.len();
                let quotes = usize::from(bare.starts_with(['"', '\'']));
                let name = bare[quotes..]
                    .find(|character| !is_word_character(character))
                    .unwrap_or(bare.len() - quotes);
                if name == 0 {
                    lexer.take(TokenKind::Operator, 2);
                } else {
                    here_documents.push((
                        bare[quotes..quotes + name].to_owned(),
                        !bare.starts_with('\''),
                    ));
                    lexer.take(TokenKind::Other, 2 + tilde);
                    let quote = &bare[..quotes];
                    if bare[quotes + name..].starts_with(quote) {
                        lexer.take(TokenKind::Keyword, name + 2 * quotes);
                    } else {
                        lexer.take(TokenKind::Normal, quotes);
                        lexer.take(TokenKind::Keyword, name);
                    }
                }
            }
            '<' if operand && {
                let name = lexer.rest()[1..]
                    .find(|character: char| !character.is_ascii_uppercase())
                    .unwrap_or(0);
                lexer.rest()[1 + name..].starts_with('>')
            } =>
            {
                lexer.take(TokenKind::Keyword, lexer.length_through(1, ">"));
            }
            '-' if operand
                && lexer
                    .peek_at(1)
                    .is_some_and(|next| next.is_ascii_alphabetic())
                && lexer.peek_at(2) == Some(' ') =>
            {
                lexer.take(TokenKind::Other, 2);
                expects_operand = true;
            }
            '0'..='9' => number(lexer),
            _ if is_word_character(character) => {
                expects_operand = word(lexer, operand);
            }
            '*' if !lexer.starts_with("**") && !lexer.starts_with("*=") => {
                expects_operand = true;
                lexer.take(TokenKind::Other, 1);
            }
            _ => {
                expects_operand = !matches!(character, ')' | ']' | '}');
                symbol(lexer, character);
            }
        }
    }
}

/// Embedded documentation, whose commands start a line with an equals sign.
fn documentation(lexer: &mut Lexer<'_>) {
    lexer.comment(lexer.line_length());
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        let ends = line.starts_with("=cut");
        if ends || !line.starts_with('=') {
            lexer.comment(line.len());
        } else {
            lexer.take(TokenKind::CommentVariable, line.len());
        }
        if ends {
            return;
        }
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}

fn symbol(lexer: &mut Lexer<'_>, character: char) {
    for operator in [
        "<=>", "**=", "||=", "&&=", "=~", "!~", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=",
        "-=", "*=", "/=", ".=", "**", "<<", ">>",
    ] {
        if lexer.starts_with(operator) {
            return lexer.take(TokenKind::Operator, operator.len());
        }
    }
    if lexer.starts_with("++") || lexer.starts_with("--") {
        let kind = if follows_variable(lexer) {
            TokenKind::Normal
        } else {
            TokenKind::Operator
        };
        return lexer.take(kind, 2);
    }
    if lexer.starts_with("//") {
        return lexer.take(TokenKind::Normal, 2);
    }
    if lexer.starts_with("->") {
        let follows_name =
            lexer.previous().is_some_and(is_word_character) && !follows_variable(lexer);
        return lexer.take(
            if follows_name {
                TokenKind::Operator
            } else {
                TokenKind::Normal
            },
            2,
        );
    }
    let kind = match character {
        '+' if lexer.peek_at(1) != Some('+') && lexer.previous() != Some('+') => {
            TokenKind::Operator
        }
        '=' | '<' | '>' | '!' | '&' | '|' | '^' | '~' | '\\' => TokenKind::Operator,
        _ => TokenKind::Normal,
    };
    lexer.take_char(kind);
}

fn follows_variable(lexer: &Lexer<'_>) -> bool {
    lexer
        .tokens
        .last()
        .is_some_and(|token| matches!(token.kind, TokenKind::Type | TokenKind::Warning))
}

/// Take a variable, if one starts here.
fn variable(lexer: &mut Lexer<'_>, expects_operand: bool) -> bool {
    let rest = lexer.rest();
    let sigil = rest.chars().next().unwrap_or('$');
    if sigil == '%' && !expects_operand {
        return false;
    }
    let count = if rest.starts_with("$#") {
        2
    } else {
        // More of them do not occur, and a run is read again at every place.
        let sigils = rest.bytes().take(64).take_while(|byte| *byte == b'$');
        sigils.count().max(1)
    };
    let after = &rest[count..];
    let name = after
        .find(|character: char| !is_word_character(character) && character != ':')
        .unwrap_or(after.len());
    let name = after[..name].trim_end_matches(':').len();
    let word = &rest[..count + name];
    let is_special = matches!(
        word,
        "$_" | "@ARGV" | "%ENV" | "$ENV" | "$ARGV" | "@INC" | "%INC" | "$0" | "$a" | "$b"
    ) && !matches!(word, "$a" | "$b")
        || (count == 1
            && name > 0
            && sigil == '$'
            && after[..name].bytes().all(|byte| byte.is_ascii_digit()));
    if name > 0 {
        lexer.take(
            if is_special {
                TokenKind::Warning
            } else {
                TokenKind::Type
            },
            count + name,
        );
        return true;
    }
    match after.chars().next() {
        Some('{') if count == 2 => lexer.take(TokenKind::Warning, count),
        Some('{') if sigil != '%' => lexer.take(TokenKind::Type, count),
        Some('$') if sigil == '@' => lexer.take(TokenKind::Type, count),
        Some('{' | '$') => {
            lexer.take(TokenKind::Operator, count);
        }
        Some(next) if sigil == '$' && "!@&/\\,;.0".contains(next) => {
            lexer.take(TokenKind::Warning, count + 1);
        }
        _ => return false,
    }
    true
}

/// Take a word and say whether an operand can follow it.
fn word(lexer: &mut Lexer<'_>, expects_operand: bool) -> bool {
    let length = lexer.span(|character| is_word_character(character) || character == ':');
    let word = lexer.rest()[..length].trim_end_matches(':');
    let after = &lexer.rest()[word.len()..];
    let next = after.trim_start().chars().next();
    let follows_arrow = lexer.source[..lexer.position].ends_with("->");
    if follows_arrow || (lexer.previous() == Some('{') && after.starts_with('}')) {
        let is_method = follows_arrow && follows_variable_arrow(lexer);
        lexer.take(
            if is_method {
                TokenKind::Type
            } else {
                TokenKind::Normal
            },
            word.len(),
        );
        return false;
    }
    if after.trim_start().starts_with("=>") {
        lexer.take(TokenKind::Normal, word.len());
        return false;
    }
    if matches!(
        word,
        "q" | "qq" | "qw" | "qr" | "qx" | "m" | "s" | "tr" | "y"
    ) && quote_like(lexer, word)
    {
        return false;
    }
    match word {
        "sub" => {
            let spaces = after.len() - after.trim_start_matches(' ').len();
            lexer.take(TokenKind::Keyword, word.len() + spaces);
            lexer.take_span(TokenKind::Function, is_word_character);
            return true;
        }
        "use" | "no" if lexer.at_line_start() => {
            lexer.take(TokenKind::Import, word.len());
            lexer.take_span(TokenKind::Comment, |character| character == ' ');
            let name = lexer.span(|character| is_word_character(character) || character == ':');
            if lexer.rest()[..name].contains("::") {
                lexer.take(TokenKind::Normal, name);
            }
            return true;
        }
        "use" | "no" if expects_operand => {
            lexer.take(TokenKind::Function, word.len());
            return true;
        }
        _ => {}
    }
    if let Some(first) = word.find("::") {
        let pair = word[first + 2..]
            .find("::")
            .map_or(word.len(), |second| first + 2 + second);
        let end = lexer.position + word.len();
        lexer.take(TokenKind::Function, pair);
        while lexer.position < end {
            lexer.take(TokenKind::Normal, 2);
            lexer.take_span(TokenKind::Function, is_word_character);
        }
        return false;
    }
    if matches!(word, "__END__" | "__DATA__") {
        lexer.take(TokenKind::Keyword, word.len());
        lexer.comment(lexer.rest().len());
        return false;
    }
    let kind = word_kind(WORDS, word);
    lexer.take(kind.unwrap_or(TokenKind::Normal), word.len());
    if word == "package" {
        lexer.take_span(TokenKind::Normal, |character| character == ' ');
        let name = lexer.span(|character| is_word_character(character) || character == ':');
        let kind = if lexer.rest()[..name].contains("::") {
            TokenKind::Function
        } else {
            TokenKind::Normal
        };
        lexer.take(kind, name);
    }
    kind.is_some() && next != Some('=')
}

/// Whether the arrow before the position comes straight after a variable.
fn follows_variable_arrow(lexer: &Lexer<'_>) -> bool {
    lexer
        .tokens
        .iter()
        .rev()
        .nth(1)
        .is_some_and(|token| matches!(token.kind, TokenKind::Type | TokenKind::Warning))
}

fn closing(open: char) -> (char, Option<char>) {
    match open {
        '(' => (')', Some(open)),
        '[' => (']', Some(open)),
        '{' => ('}', Some(open)),
        '<' => ('>', Some(open)),
        _ => (open, None),
    }
}

fn quote_like(lexer: &mut Lexer<'_>, name: &str) -> bool {
    let Some(open) = lexer.rest()[name.len()..].chars().next().filter(|open| {
        open.is_ascii_punctuation() && !matches!(open, ',' | ';' | ')' | '=' | '_' | '-')
    }) else {
        return false;
    };
    let (close, nested) = closing(open);
    if name == "qw" {
        lexer.take(TokenKind::Function, 2);
        lexer.take(
            TokenKind::Normal,
            lexer.length_through(1, &close.to_string()),
        );
        return true;
    }
    lexer.take(TokenKind::Other, name.len() + 1);
    match name {
        "q" => plain(lexer, close, nested),
        "qq" | "qx" => interpolated(lexer, close, nested, TokenKind::String),
        "m" | "qr" => pattern(lexer, close, nested),
        "s" => {
            pattern_body(lexer, close, nested);
            if nested.is_some() {
                lexer.take_span(TokenKind::Normal, char::is_whitespace);
                lexer.take(TokenKind::Other, usize::from(lexer.peek() == nested));
            }
            interpolated(lexer, close, nested, TokenKind::String);
            lexer.take_span(TokenKind::Other, |character| character.is_ascii_lowercase());
        }
        _ => {
            for _ in 0..2 {
                let length = lexer.length_through(0, &close.to_string());
                lexer.take(TokenKind::Other, length);
            }
            lexer.take_span(TokenKind::Other, |character| character.is_ascii_lowercase());
        }
    }
    true
}

fn plain(lexer: &mut Lexer<'_>, close: char, nested: Option<char>) {
    let mut depth = 0usize;
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("\\\\") || (character == '\\' && lexer.peek_at(1) == Some(close)) {
            lexer.take(TokenKind::Character, 2);
        } else if character == close && depth == 0 {
            return lexer.take(TokenKind::Other, 1);
        } else {
            depth += usize::from(Some(character) == nested);
            depth -= usize::from(character == close);
            lexer.take_char(if character == '\n' {
                TokenKind::Normal
            } else {
                TokenKind::SpecialString
            });
        }
    }
}

fn interpolated(lexer: &mut Lexer<'_>, close: char, nested: Option<char>, kind: TokenKind) {
    let mut depth = 0usize;
    while let Some(character) = lexer.peek() {
        if character == '\\' {
            let next = lexer.peek_at(1);
            let is_escape = next.is_some_and(|next| "ntrfbae0x\\\"$".contains(next));
            lexer.take(
                if is_escape {
                    TokenKind::Character
                } else {
                    kind
                },
                1 + next.map_or(0, char::len_utf8),
            );
        } else if character == close && depth == 0 {
            return lexer.take(TokenKind::Other, 1);
        } else if lexer.starts_with("%-") || lexer.starts_with("%+") {
            // These are the names of variables too.
            lexer.take(TokenKind::Warning, 2);
            lexer.take_span(TokenKind::Type, is_word_character);
        } else if character == '%'
            && lexer
                .peek_at(1)
                .is_some_and(|next| next.is_ascii_alphabetic())
        {
            string_variable(lexer);
        } else if matches!(character, '$' | '@') && string_variable(lexer) {
        } else {
            depth += usize::from(Some(character) == nested);
            depth -= usize::from(character == close);
            lexer.take_char(if character == '\n' {
                TokenKind::Normal
            } else {
                kind
            });
        }
    }
}

/// A variable inside a string, where only a name can follow the sigil.
fn string_variable(lexer: &mut Lexer<'_>) -> bool {
    let rest = &lexer.rest()[1..];
    let name = rest
        .find(|character| !is_word_character(character))
        .unwrap_or(rest.len());
    if name > 0 {
        let is_special =
            &rest[..name] == "_" || rest[..name].bytes().all(|byte| byte.is_ascii_digit());
        lexer.take(
            if is_special {
                TokenKind::Warning
            } else {
                TokenKind::Type
            },
            1 + name,
        );
        let arrow = lexer.starts_with("->");
        if arrow {
            lexer.take(TokenKind::Normal, 2);
            lexer.take_span(TokenKind::Type, is_word_character);
        }
        return true;
    }
    if rest.starts_with('{')
        && lexer.starts_with("$")
        && let Some(end) = rest[1..].find(|character| !is_word_character(character))
        && rest[1 + end..].starts_with('}')
    {
        let end = 1 + end;
        lexer.take(TokenKind::Type, end + 2);
        return true;
    }
    let is_reference = rest.starts_with(['{', '$']);
    lexer.take(TokenKind::Type, usize::from(is_reference));
    is_reference
}

fn pattern(lexer: &mut Lexer<'_>, close: char, nested: Option<char>) {
    pattern_body(lexer, close, nested);
    lexer.take_span(TokenKind::Other, |character| character.is_ascii_lowercase());
}

fn pattern_body(lexer: &mut Lexer<'_>, close: char, nested: Option<char>) {
    let mut depth = 0usize;
    while let Some(character) = lexer.peek() {
        match character {
            '\\' => {
                let next = lexer.peek_at(1);
                let kind = if next.is_some_and(|next| "dDwWsS".contains(next)) {
                    TokenKind::BaseN
                } else {
                    TokenKind::Character
                };
                lexer.take(kind, 1 + next.map_or(0, char::len_utf8));
            }
            _ if character == close && depth == 0 => return lexer.take(TokenKind::Other, 1),
            '$' if lexer
                .peek_at(1)
                .is_some_and(|next| next.is_alphabetic() || next == '_') =>
            {
                string_variable(lexer);
            }
            '[' if nested != Some('[') => {
                let line = lexer.nearby_line();
                let mut escaped = false;
                let end = line.find(|character| {
                    let ends = character == ']' && !escaped;
                    escaped = character == '\\' && !escaped;
                    ends
                });
                lexer.take(TokenKind::BaseN, end.map_or(1, |index| index + 1));
            }
            '^' | '$' | '*' | '+' | '?' | '|' | '(' | ')' if Some(character) != nested => {
                lexer.take(TokenKind::Character, 1);
            }
            _ => {
                depth += usize::from(Some(character) == nested);
                depth -= usize::from(character == close);
                lexer.take_char(TokenKind::Other);
            }
        }
    }
}

fn here_document(lexer: &mut Lexer<'_>, name: &str, interpolates: bool) {
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        if line.trim() == name {
            return lexer.take(TokenKind::Keyword, line.len());
        }
        let end = lexer.position + line.len();
        while lexer.position < end {
            if interpolates && matches!(lexer.peek(), Some('$' | '@')) && string_variable(lexer) {
                continue;
            }
            lexer.take_char(TokenKind::String);
        }
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}

fn number(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let prefix = rest.as_bytes().get(1).map(u8::to_ascii_lowercase);
    if rest.starts_with('0') && matches!(prefix, Some(b'x' | b'b' | b'0'..=b'7')) {
        return lexer.take_span(TokenKind::BaseN, |character| {
            character.is_ascii_hexdigit() || matches!(character, '_' | 'x' | 'X')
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
    lexer.take(kind, end);
}
