use super::{Lexer, TokenKind, contains};

const FLOW: &[&str] = &[
    "break", "case", "continue", "do", "done", "elif", "else", "esac", "fi", "for", "if", "return",
    "select", "then", "until", "while",
];
const BUILT_INS: &[&str] = &[
    ".", ":", "[", "alias", "bg", "bind", "builtin", "caller", "cd", "command", "compgen",
    "complete", "coproc", "declare", "dirs", "disown", "echo", "enable", "eval", "exec", "exit",
    "export", "fc", "fg", "getopts", "hash", "help", "history", "jobs", "kill", "let", "local",
    "logout", "popd", "printf", "pushd", "pwd", "read", "readonly", "set", "shift", "shopt",
    "source", "suspend", "test", "time", "times", "trap", "type", "typeset", "ulimit", "umask",
    "unalias", "unset", "wait",
];
const COMMANDS: &[&str] = &[
    "ar",
    "autoconf",
    "automake",
    "awk",
    "base64",
    "basename",
    "bash",
    "bc",
    "bison",
    "bunzip2",
    "bzcat",
    "bzip2",
    "cal",
    "cat",
    "cc",
    "chattr",
    "chgrp",
    "chmod",
    "chown",
    "chroot",
    "cksum",
    "clang",
    "clear",
    "cmake",
    "cmp",
    "comm",
    "cp",
    "cpio",
    "crontab",
    "csplit",
    "cut",
    "date",
    "dc",
    "dd",
    "df",
    "diff",
    "dirname",
    "dmesg",
    "du",
    "ed",
    "egrep",
    "env",
    "expand",
    "expr",
    "false",
    "fgrep",
    "file",
    "find",
    "flex",
    "fmt",
    "fold",
    "free",
    "ftp",
    "fuser",
    "gawk",
    "gcc",
    "gdb",
    "getopt",
    "gettext",
    "git",
    "grep",
    "groff",
    "groups",
    "gs",
    "gunzip",
    "gzip",
    "head",
    "hexdump",
    "hostname",
    "iconv",
    "id",
    "install",
    "join",
    "kdialog",
    "killall",
    "last",
    "ld",
    "less",
    "lex",
    "ln",
    "locate",
    "login",
    "lp",
    "lpr",
    "ls",
    "lsattr",
    "lsmod",
    "m4",
    "make",
    "man",
    "md5sum",
    "mkdir",
    "mkfifo",
    "mknod",
    "mktemp",
    "more",
    "mount",
    "msgfmt",
    "mv",
    "nano",
    "netstat",
    "nice",
    "nl",
    "nm",
    "nmap",
    "nohup",
    "nroff",
    "numfmt",
    "od",
    "passwd",
    "paste",
    "patch",
    "perl",
    "pidof",
    "ping",
    "pr",
    "printenv",
    "ps",
    "ps2pdf",
    "readlink",
    "realpath",
    "rev",
    "rm",
    "rmdir",
    "rsync",
    "scp",
    "sed",
    "seq",
    "sh",
    "sha1sum",
    "sha256sum",
    "shred",
    "shuf",
    "sleep",
    "sort",
    "split",
    "ssh",
    "stat",
    "strings",
    "strip",
    "stty",
    "su",
    "sudo",
    "sum",
    "svn",
    "sync",
    "tac",
    "tail",
    "tar",
    "tee",
    "touch",
    "tput",
    "tr",
    "troff",
    "true",
    "truncate",
    "tty",
    "umount",
    "uname",
    "unexpand",
    "uniq",
    "unxz",
    "unzip",
    "updatedb",
    "uptime",
    "vi",
    "vmstat",
    "w",
    "wall",
    "wc",
    "wget",
    "whereis",
    "which",
    "who",
    "whoami",
    "write",
    "xargs",
    "xdg-open",
    "xz",
    "yacc",
    "yes",
    "zcat",
    "zip",
    "zsh",
];
/// Built-in commands whose arguments name variables.
const DECLARING: &[&str] = &[
    "declare", "export", "getopts", "local", "read", "readonly", "typeset", "unset",
];
const SEPARATORS: &str = ";&|<>() \t\n";

/// How far braces look for their end or for the start of their word.
const NEARBY_BRACES: usize = 1024;

/// Substitutions nested deeper than this are read as plain text.
const MAX_NESTING: usize = 32;

/// What the current word is.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Expect {
    Command,
    Argument,
    /// An argument that names a variable.
    Variable,
    /// A `case` pattern.
    Pattern,
    /// Inside `[ ]`.
    Test,
    /// Inside `[[ ]]`, where braces have no meaning.
    Condition,
    /// The number after `return`.
    Status,
}

/// What ends a list of commands.
#[derive(Clone, Copy, Eq, PartialEq)]
enum End {
    Source,
    Parenthesis,
    Backquote,
}

/// The word after a redirection, which is no command.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Target {
    None,
    Awaited,
    Begun,
}

struct HereDocument {
    word: String,
    is_literal: bool,
    is_indented: bool,
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    commands(lexer, End::Source, 0);
}

fn commands(lexer: &mut Lexer<'_>, end: End, nesting: usize) {
    let mut expect = Expect::Command;
    let mut cases = 0_usize;
    let mut awaits_in = false;
    // Whether that `in` belongs to a `case`.
    let mut in_starts_patterns = false;
    let mut documents: Vec<HereDocument> = Vec::new();
    // The `{`, `(` and `<(` that are open here.
    let mut groups: Vec<char> = Vec::new();
    // What the open `<(` were in the place of.
    let mut before_substitutions: Vec<Expect> = Vec::new();
    let mut open_parentheses = 0_usize;
    let mut open_braces = 0_usize;
    // Where a name such as the one after `function` ends. More of a word there is
    // a command.
    let mut command_start = None;
    // The command so far has only expansions, quotations and braces.
    let mut is_expanded = false;
    // Only blanks follow a word such as `if`.
    let mut follows_flow = false;
    // Where the last expansion or other part of a word ends.
    let mut part_end = None;
    let mut target = Target::None;
    // Where the plain text ends that is being read. Looking for it once keeps a
    // long word linear.
    let mut word_end = 0;
    while let Some(character) = lexer.peek() {
        let at_word_start = part_end != Some(lexer.position)
            && lexer
                .previous()
                .is_none_or(|previous| SEPARATORS.contains(previous) || previous == '`');
        target = match target {
            Target::Awaited if matches!(character, ' ' | '\t') => Target::Awaited,
            Target::Awaited | Target::Begun if !SEPARATORS.contains(character) => Target::Begun,
            _ => Target::None,
        };
        follows_flow &= matches!(character, ' ' | '\t' | '(');
        is_expanded &= character == '(' || !SEPARATORS.contains(character);
        match character {
            ')' if end == End::Parenthesis
                && expect != Expect::Pattern
                && open_parentheses == 0 =>
            {
                return;
            }
            '`' if end == End::Backquote => return,
            '\\' if lexer.starts_with("\\\n") => {
                lexer.take(TokenKind::Type, 1);
                lexer.take(TokenKind::Normal, 1);
                continue;
            }
            '\n' => {
                lexer.take(TokenKind::Normal, 1);
                for document in documents.drain(..) {
                    here_document(lexer, &document, nesting);
                }
                if expect != Expect::Pattern {
                    expect = Expect::Command;
                }
                continue;
            }
            ' ' | '\t' => {
                lexer.take_char(TokenKind::Normal);
                continue;
            }
            '#' if at_word_start => {
                let length = lexer.line_length();
                lexer.comment(length);
                continue;
            }
            '<' | '>' if expect == Expect::Test => {
                lexer.take(TokenKind::Error, 1);
                continue;
            }
            '<' | '>' => {
                if let Some(document) = redirection(lexer) {
                    documents.push(document);
                } else if lexer.previous().is_some_and(|last| "<>&|".contains(last)) {
                    target = Target::Awaited;
                } else if lexer.previous() == Some('(') {
                    groups.push('<');
                    before_substitutions.push(expect);
                    open_parentheses += 1;
                    expect = Expect::Command;
                }
                continue;
            }
            '&' if lexer.starts_with("&>") => {
                let length = if lexer.starts_with("&>>") { 3 } else { 2 };
                lexer.take(TokenKind::Operator, length);
                target = Target::Awaited;
                continue;
            }
            ';' if cases > 0 && lexer.starts_with(";;") => {
                lexer.take(TokenKind::ControlFlow, 2);
                expect = Expect::Pattern;
                continue;
            }
            ';' | '&' | '|' => {
                let length = if lexer.starts_with("|&") {
                    2
                } else {
                    1 + usize::from(lexer.peek_at(1) == Some(character))
                };
                lexer.take(TokenKind::Keyword, length);
                if !matches!(expect, Expect::Pattern)
                    && !(expect == Expect::Condition && length == 2)
                {
                    expect = Expect::Command;
                }
                continue;
            }
            '(' if expect == Expect::Pattern => {
                lexer.take(TokenKind::Keyword, 1);
                continue;
            }
            '(' | ')' if expect == Expect::Test => {
                lexer.take(TokenKind::Error, 1);
                continue;
            }
            '(' | ')' if expect == Expect::Condition => {
                lexer.take(TokenKind::Operator, 1);
                continue;
            }
            ')' if groups.last() == Some(&'<') => {
                lexer.take(TokenKind::Operator, 1);
                groups.pop();
                open_parentheses -= 1;
                expect = before_substitutions.pop().unwrap_or(Expect::Argument);
                continue;
            }
            ')' => {
                let kind = if expect == Expect::Pattern {
                    TokenKind::Keyword
                } else if closes_group(&mut groups, '(') {
                    open_parentheses -= 1;
                    TokenKind::Keyword
                } else {
                    TokenKind::Error
                };
                lexer.take(kind, 1);
                expect = Expect::Command;
                continue;
            }
            // As in `export f()`.
            '(' if expect == Expect::Variable && part_end != Some(lexer.position) => {
                array(lexer, nesting);
                continue;
            }
            '(' if lexer.starts_with("((") => {
                lexer.take(TokenKind::Keyword, 2);
                arithmetic(lexer, nesting);
                if lexer.starts_with("))") {
                    lexer.take(TokenKind::Keyword, 2);
                }
                expect = Expect::Command;
                continue;
            }
            '(' => {
                // Only a command can be a group, or have one right after a name
                // that is not plain text. One can also follow a word like `if`.
                let kind = if expect == Expect::Command || is_expanded || follows_flow {
                    TokenKind::Keyword
                } else {
                    TokenKind::Error
                };
                lexer.take(kind, 1);
                groups.push('(');
                open_parentheses += 1;
                is_expanded = false;
                follows_flow = false;
                expect = Expect::Command;
                continue;
            }
            _ => {}
        }
        if lexer.position >= word_end {
            word_end = lexer.position + plain_word_length(lexer.rest());
        }
        let length = word_end - lexer.position;
        let word = &lexer.rest()[..length];
        if is_expanded && !matches!(character, '$' | '"' | '\'') {
            is_expanded = false;
            let length = plain_word_length(lexer.rest());
            if braces_in_command(lexer, length, nesting) {
                is_expanded = lexer.previous() == Some('}');
                continue;
            }
            if character != '`' {
                lexer.take(TokenKind::Extension, command_word_length(lexer.rest()));
                continue;
            }
        }
        let is_command = at_word_start || command_start == Some(lexer.position);
        if at_word_start && is_number(word) && lexer.rest()[length..].starts_with(['<', '>']) {
            lexer.take(TokenKind::Number, length);
            continue;
        }
        if is_command && expect == Expect::Command && target == Target::None {
            if let Some(length) = function_name_length(lexer.rest()) {
                lexer.take(TokenKind::Function, length);
                continue;
            }
            if let Some(name) = assignment_length(lexer.rest()) {
                assignment(lexer, name, nesting);
                continue;
            }
            if let Some(name) = subscripted_name_length(lexer.rest()) {
                lexer.take(TokenKind::Variable, name);
                while subscript_length(lexer.rest()).is_some() {
                    subscript(lexer, TokenKind::Operator, nesting);
                }
                if lexer.starts_with("=") || lexer.starts_with("+=") {
                    assigned_value(lexer, nesting);
                } else {
                    command_start = Some(lexer.position);
                }
                continue;
            }
            // Without a `{` before it, the brace is no part of the word.
            if character == '}' && open_braces == 0 {
                lexer.take(TokenKind::Error, 1);
                command_start = Some(lexer.position);
                continue;
            }
            match word {
                "{" => {
                    lexer.take(TokenKind::Keyword, 1);
                    groups.push('{');
                    open_braces += 1;
                    continue;
                }
                "}" => {
                    let kind = if closes_group(&mut groups, '{') {
                        open_braces -= 1;
                        TokenKind::Keyword
                    } else {
                        TokenKind::Error
                    };
                    lexer.take(kind, 1);
                    continue;
                }
                "!" => {
                    let length = if lexer.starts_with("! ") { 2 } else { 1 };
                    lexer.take(TokenKind::Other, length);
                    continue;
                }
                "[[" => {
                    lexer.take(TokenKind::Keyword, 2);
                    expect = Expect::Condition;
                    continue;
                }
                "function" => {
                    lexer.take(TokenKind::Keyword, 8);
                    let spaces = lexer.span(|next| next == ' ');
                    let name = lexer.rest()[spaces..]
                        .find(|next: char| SEPARATORS.contains(next) || ends_name(next))
                        .unwrap_or(lexer.rest().len() - spaces);
                    if name > 0 {
                        let length = spaces + name;
                        let parentheses = parentheses_length(&lexer.rest()[length..]);
                        lexer.take(TokenKind::Function, length + parentheses.unwrap_or(0));
                        command_start = Some(lexer.position);
                    }
                    continue;
                }
                _ => {}
            }
            if braces_in_command(lexer, length, nesting) {
                is_expanded = lexer.previous() == Some('}');
                expect = Expect::Argument;
                continue;
            }
            let after = &lexer.rest()[length..];
            let is_listed = contains(BUILT_INS, word) || contains(COMMANDS, word);
            let is_static = !after.starts_with(['$', '"', '\''])
                && (is_listed || !after.starts_with('\\'))
                && (end == End::Backquote || !after.starts_with('`'));
            if is_static && length > 0 {
                if contains(FLOW, word) {
                    lexer.take(TokenKind::ControlFlow, length);
                    follows_flow = true;
                    match word {
                        "case" => {
                            cases += 1;
                            awaits_in = true;
                            in_starts_patterns = true;
                            expect = Expect::Argument;
                        }
                        "for" | "select" => {
                            awaits_in = true;
                            in_starts_patterns = false;
                            expect = Expect::Argument;
                        }
                        "esac" => {
                            cases = cases.saturating_sub(1);
                        }
                        "return" => expect = Expect::Status,
                        _ => {}
                    }
                } else if contains(BUILT_INS, word) {
                    lexer.take(TokenKind::BuiltIn, length);
                    expect = match word {
                        "[" => Expect::Test,
                        "time" | "test" => Expect::Argument,
                        "let" => {
                            lexer.take(TokenKind::Normal, lexer.span(|next| next == ' '));
                            arithmetic_until(lexer, nesting, Some('('));
                            Expect::Argument
                        }
                        _ if contains(DECLARING, word) => Expect::Variable,
                        _ => Expect::Argument,
                    };
                } else {
                    let kind = if contains(COMMANDS, word) {
                        TokenKind::Function
                    } else {
                        TokenKind::Extension
                    };
                    lexer.take(kind, length);
                    expect = Expect::Argument;
                }
                continue;
            }
            expect = Expect::Argument;
            if matches!(character, '$' | '"' | '\'') {
                is_expanded = true;
            } else if character != '`' {
                lexer.take(TokenKind::Extension, command_word_length(lexer.rest()));
                continue;
            }
        }
        if awaits_in && at_word_start && word == "in" {
            lexer.take(TokenKind::Keyword, 2);
            awaits_in = false;
            if in_starts_patterns {
                expect = Expect::Pattern;
            }
            continue;
        }
        if expect == Expect::Pattern && at_word_start && word == "esac" {
            lexer.take(TokenKind::ControlFlow, 4);
            cases = cases.saturating_sub(1);
            expect = Expect::Argument;
            continue;
        }
        if matches!(expect, Expect::Test | Expect::Condition) && at_word_start {
            match word {
                "]" => {
                    lexer.take(TokenKind::BuiltIn, 1);
                    expect = Expect::Command;
                    continue;
                }
                "]]" => {
                    lexer.take(TokenKind::Keyword, 2);
                    expect = Expect::Command;
                    continue;
                }
                "=~" if expect == Expect::Condition => {
                    lexer.take(TokenKind::Other, length);
                    lexer.take_span(TokenKind::Normal, |next| matches!(next, ' ' | '\t'));
                    regular_expression(lexer, nesting);
                    continue;
                }
                "!" | "=" | "==" | "!=" => {
                    lexer.take(TokenKind::Other, length);
                    continue;
                }
                _ if is_option(word) => {
                    lexer.take(TokenKind::Other, length);
                    continue;
                }
                _ => {}
            }
        }
        if expect == Expect::Status && at_word_start && is_number(word) {
            lexer.take(TokenKind::Number, length);
            continue;
        }
        if expect == Expect::Variable && at_word_start {
            if let Some(name) = assignment_length(lexer.rest()) {
                assignment(lexer, name, nesting);
                continue;
            }
            if let Some(name) = subscripted_name_length(lexer.rest()) {
                lexer.take(TokenKind::Variable, name);
                subscript(lexer, TokenKind::Variable, nesting);
                if lexer.starts_with("=") || lexer.starts_with("+=") {
                    assigned_value(lexer, nesting);
                }
                continue;
            }
            if word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') {
                lexer.take(TokenKind::Variable, name_length(word));
                continue;
            }
        }
        if matches!(expect, Expect::Argument | Expect::Variable | Expect::Status)
            && at_word_start
            && (word == "-" || is_option(word))
        {
            let name = word
                .match_indices(['=', '{'])
                .find(|(start, mark)| {
                    let rest = &lexer.rest()[*start..];
                    *mark == "="
                        || brace_list_length(rest).is_some()
                        || *start == 1 && brace_range(rest).is_some()
                })
                .map_or(length, |(start, _)| start);
            lexer.take(TokenKind::Attribute, name);
            if lexer.starts_with("=") {
                lexer.take(TokenKind::Operator, 1);
            }
            continue;
        }
        if character == '{' && (expect == Expect::Condition || awaits_in) {
            lexer.take(TokenKind::Normal, 1);
            continue;
        }
        let plain = if expect == Expect::Pattern {
            TokenKind::SpecialString
        } else {
            TokenKind::Normal
        };
        word_part(lexer, plain, nesting);
        part_end = Some(lexer.position);
    }
}

/// Close the innermost group if `open` began it.
fn closes_group(groups: &mut Vec<char>, open: char) -> bool {
    let closes = groups.last() == Some(&open);
    if closes {
        groups.pop();
    }
    closes
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_option(word: &str) -> bool {
    word.len() > 1
        && word.starts_with('-')
        && word[1..].starts_with(|next: char| next.is_ascii_alphanumeric() || "-{".contains(next))
}

/// Lex the name of a command that has braces to expand. Returns whether it
/// has any.
fn braces_in_command(lexer: &mut Lexer<'_>, length: usize, nesting: usize) -> bool {
    let end = lexer.position + length;
    let mut has_braces = false;
    while lexer.position < end {
        let rest = lexer.rest();
        let braces = rest[..end - lexer.position]
            .match_indices('{')
            .map(|(start, _)| start)
            .find(|start| {
                let rest = &rest[*start..];
                brace_range(rest).is_some() || brace_list_length(rest).is_some()
            });
        match braces {
            Some(start) => {
                has_braces = true;
                lexer.take(TokenKind::Extension, start);
                expand_braces(lexer, true, nesting);
            }
            None if has_braces => lexer.take(TokenKind::Extension, end - lexer.position),
            None => return false,
        }
    }
    has_braces
}

/// Lex a range or a list in braces. Returns whether there is one.
fn expand_braces(lexer: &mut Lexer<'_>, may_be_range: bool, nesting: usize) -> bool {
    if let Some(parts) = brace_range(lexer.rest()).filter(|_| may_be_range) {
        for (kind, length) in parts {
            lexer.take(kind, length);
        }
        return true;
    }
    let Some(length) = brace_list_length(lexer.rest()) else {
        return false;
    };
    let end = lexer.position + length;
    while lexer.position < end {
        match lexer.peek() {
            Some(',') => lexer.take(TokenKind::Operator, 1),
            Some('{') => {
                let parts = brace_range(lexer.rest());
                for (kind, length) in parts.unwrap_or(vec![(TokenKind::Type, 1)]) {
                    lexer.take(kind, length);
                }
            }
            // What follows such a substitution is no list for Pandoc.
            Some('`') if expansion(lexer, nesting) => return true,
            Some('"' | '\'' | '$' | '`' | '\\' | '*' | '?') => {
                word_part(lexer, TokenKind::Type, nesting);
            }
            _ => lexer.take_char(TokenKind::Type),
        }
    }
    true
}

/// The tokens of a range such as `{1..10..2}` or `{a..e}`.
fn brace_range(source: &str) -> Option<Vec<(TokenKind, usize)>> {
    let number = |source: &str| {
        let sign = usize::from(source.starts_with(['-', '+']));
        let digits = source[sign..].bytes().take_while(u8::is_ascii_digit);
        Some(digits.count())
            .filter(|count| *count > 0)
            .map(|count| (TokenKind::Number, sign + count))
    };
    let letter = |source: &str| {
        source
            .starts_with(|first: char| first.is_ascii_alphabetic())
            .then_some((TokenKind::Normal, 1))
    };
    let mut rest = source.strip_prefix('{')?;
    let mut parts = vec![(TokenKind::Type, 1)];
    let first = number(rest).or_else(|| letter(rest))?;
    parts.push(first);
    rest = &rest[first.1..];
    for index in 0..2 {
        let Some(after) = rest.strip_prefix("..") else {
            break;
        };
        let part = if index == 0 && first.0 == TokenKind::Normal {
            letter(after)
        } else {
            number(after)
        }?;
        parts.extend([(TokenKind::Type, 2), part]);
        rest = &after[part.1..];
    }
    (parts.len() > 2 && rest.starts_with('}')).then(|| {
        parts.push((TokenKind::Type, 1));
        parts
    })
}

/// Length of a list such as `{a,b}`, which has a comma outside inner braces. A
/// substitution such as `$(a)` can be in it if it has no spaces.
fn brace_list_length(source: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut has_comma = false;
    let mut quote = None;
    let mut characters = source
        .char_indices()
        .take_while(|(index, _)| *index < NEARBY_BRACES);
    while let Some((index, character)) = characters.next() {
        match character {
            '\n' => return None,
            '`' if quote == Some('"') => return None,
            _ if quote.is_some() => quote = quote.filter(|quote| *quote != character),
            '"' | '\'' => quote = Some(character),
            '\\' => {
                characters.next();
            }
            '{' => depth += 1,
            '}' if depth == 1 => return has_comma.then_some(index + 1),
            '}' => depth -= 1,
            ',' => has_comma |= depth == 1,
            '(' | ')' => {}
            _ if SEPARATORS.contains(character) => return None,
            _ => {}
        }
    }
    None
}

/// Whether braces here can be a range: they cannot in the later parts of a
/// path or in the target of a redirection.
fn may_be_range(lexer: &Lexer<'_>) -> bool {
    let before = &lexer.source[..lexer.position];
    let word = before
        .char_indices()
        .rev()
        .take(NEARBY_BRACES)
        .take_while(|(_, character)| *character != '/' && !SEPARATORS.contains(*character))
        .last()
        .map_or(before.len(), |(start, _)| start);
    let before = &before[..word];
    !before.ends_with('/') && !before.trim_end_matches([' ', '\t']).ends_with(['<', '>'])
}

/// Length of a word up to anything with a meaning of its own.
fn plain_word_length(source: &str) -> usize {
    source
        .find(|character: char| {
            SEPARATORS.contains(character) || matches!(character, '$' | '"' | '\'' | '`' | '\\')
        })
        .unwrap_or(source.len())
}

/// Length of a command up to an expansion or a quotation. It has the characters
/// that a backslash makes plain.
fn command_word_length(source: &str) -> usize {
    let mut characters = source.char_indices();
    while let Some((index, character)) = characters.next() {
        let is_escape = character == '\\' && !source[index..].starts_with("\\\n");
        if is_escape {
            characters.next();
        } else if SEPARATORS.contains(character) || "$\"'`\\".contains(character) {
            return index;
        }
    }
    source.len()
}

/// What the name of a function cannot have in it.
fn ends_name(character: char) -> bool {
    "{}$\"'`\\*?=".contains(character)
}

/// Length of the `()` after the name of a function, with the blanks before it.
fn parentheses_length(source: &str) -> Option<usize> {
    let after = source.trim_start_matches([' ', '\t']);
    after
        .starts_with("()")
        .then_some(source.len() - after.len() + 2)
}

/// Length of `name()` where a function is defined.
fn function_name_length(source: &str) -> Option<usize> {
    let name =
        source.find(|next: char| SEPARATORS.contains(next) || ends_name(next) || next == '[')?;
    if name == 0 || contains(FLOW, &source[..name]) {
        return None;
    }
    parentheses_length(&source[name..]).map(|length| name + length)
}

/// Length of the variable name in an assignment.
fn assignment_length(source: &str) -> Option<usize> {
    let name =
        source.find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))?;
    let is_name = source.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_');
    let after = &source[name..];
    (is_name && (after.starts_with('=') || after.starts_with("+="))).then_some(name)
}

fn name_length(source: &str) -> usize {
    source
        .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .unwrap_or(source.len())
}

/// Length of the name of a variable with a subscript.
fn subscripted_name_length(source: &str) -> Option<usize> {
    let name = name_length(source);
    let is_name = source.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_');
    (is_name && subscript_length(&source[name..]).is_some()).then_some(name)
}

/// Length of a subscript in brackets that is not empty.
fn subscript_length(source: &str) -> Option<usize> {
    let inside = super::cut(source.strip_prefix('[')?);
    inside
        .find([']', '\n'])
        .filter(|end| *end > 0 && inside[*end..].starts_with(']'))
        .map(|end| end + 2)
}

fn subscript(lexer: &mut Lexer<'_>, bracket: TokenKind, nesting: usize) {
    lexer.take(bracket, 1);
    lexer.take_span(TokenKind::Number, |next| next.is_ascii_digit());
    while let Some(character) = lexer.peek() {
        match character {
            ']' => return lexer.take(TokenKind::Operator, 1),
            '\n' => return,
            '$' | '`' | '"' | '\'' | '\\' | '*' | '?' => {
                word_part(lexer, TokenKind::Normal, nesting);
            }
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

/// Take the pattern after `=~`, up to white space outside its groups.
fn regular_expression(lexer: &mut Lexer<'_>, nesting: usize) {
    let mut depth = 0_usize;
    while let Some(character) = lexer.peek() {
        match character {
            '\n' if depth > 0 => lexer.take(TokenKind::Normal, 1),
            _ if character.is_whitespace() && depth == 0 => return,
            '(' => {
                depth += 1;
                lexer.take(TokenKind::Operator, 1);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                lexer.take(TokenKind::Operator, 1);
            }
            '|' | '^' | '.' | '*' | '+' | '?' => lexer.take(TokenKind::Preprocessor, 1),
            '$' if !expansion(lexer, nesting) => lexer.take(TokenKind::Operator, 1),
            '$' => {}
            '"' | '\'' | '`' | '\\' => word_part(lexer, TokenKind::SpecialString, nesting),
            '[' => character_set(lexer, nesting),
            '{' => {
                let count = lexer.nearby()[1..]
                    .find(|next: char| !(next.is_ascii_digit() || next == ','))
                    .filter(|end| *end > 0 && lexer.rest()[1 + end..].starts_with('}'));
                let Some(count) = count else {
                    lexer.take(TokenKind::SpecialString, 1);
                    continue;
                };
                lexer.take(TokenKind::Variable, 1);
                let end = lexer.position + count;
                while lexer.position < end {
                    lexer.take_span(TokenKind::Number, |next| next.is_ascii_digit());
                    lexer.take(TokenKind::Operator, usize::from(lexer.starts_with(",")));
                }
                lexer.take(TokenKind::Variable, 1);
            }
            _ => lexer.take_char(TokenKind::SpecialString),
        }
    }
}

/// Take a set of characters in brackets.
fn character_set(lexer: &mut Lexer<'_>, nesting: usize) {
    lexer.take(TokenKind::Operator, 1);
    lexer.take(TokenKind::Operator, usize::from(lexer.starts_with("^")));
    let start = lexer.position;
    while let Some(character) = lexer.peek() {
        let is_first = lexer.position == start;
        match character {
            _ if character.is_whitespace() => return,
            ']' if !is_first => return lexer.take(TokenKind::Operator, 1),
            '[' if lexer.starts_with("[:") => {
                lexer.take(TokenKind::Operator, 2);
                lexer.take_span(TokenKind::Variable, |next| next.is_ascii_alphabetic());
                lexer.take(
                    TokenKind::Operator,
                    2 * usize::from(lexer.starts_with(":]")),
                );
            }
            '-' if !is_first && !lexer.starts_with("-]") => lexer.take(TokenKind::Operator, 1),
            '$' | '`' | '"' | '\'' | '\\' => {
                word_part(lexer, TokenKind::SpecialString, nesting);
            }
            _ => lexer.take_char(TokenKind::SpecialString),
        }
    }
}

fn assignment(lexer: &mut Lexer<'_>, name: usize, nesting: usize) {
    lexer.take(TokenKind::Variable, name);
    assigned_value(lexer, nesting);
}

/// Take the operator of an assignment and an array after it. Another value is
/// left.
fn assigned_value(lexer: &mut Lexer<'_>, nesting: usize) {
    let operator = if lexer.starts_with("+=") { 2 } else { 1 };
    lexer.take(TokenKind::Operator, operator);
    if lexer.starts_with("(") {
        array(lexer, nesting);
    }
}

/// Take words in parentheses.
fn array(lexer: &mut Lexer<'_>, nesting: usize) {
    lexer.take(TokenKind::Variable, 1);
    while let Some(character) = lexer.peek() {
        match character {
            ')' => return lexer.take(TokenKind::Variable, 1),
            ' ' | '\t' | '\n' => lexer.take_char(TokenKind::Normal),
            _ => word_part(lexer, TokenKind::Normal, nesting),
        }
    }
}

/// One part of a word: text, a quotation, an expansion or a pattern.
fn word_part(lexer: &mut Lexer<'_>, plain: TokenKind, nesting: usize) {
    let Some(character) = lexer.peek() else {
        return;
    };
    match character {
        '"' => quoted(lexer, nesting),
        '\'' => {
            let length = lexer.rest()[1..]
                .find('\'')
                .map_or(lexer.rest().len(), |end| end + 2);
            lexer.take(TokenKind::String, length);
        }
        '$' | '`' => {
            if !expansion(lexer, nesting) {
                lexer.take(plain, 1);
            }
        }
        '\\' => {
            let next = lexer.rest()[1..]
                .chars()
                .next()
                .filter(|next| *next != '\n')
                .map_or(0, char::len_utf8);
            lexer.take(TokenKind::Type, 1 + next);
        }
        '*' | '?' => lexer.take_char(TokenKind::Preprocessor),
        '[' if plain == TokenKind::Normal => {
            let close =
                lexer.nearby()[1..].find(|next: char| next == ']' || SEPARATORS.contains(next));
            match close {
                Some(close) if close > 0 && lexer.rest()[1 + close..].starts_with(']') => {
                    lexer.take(TokenKind::Preprocessor, 1);
                    lexer.take(TokenKind::SpecialString, close);
                    lexer.take(TokenKind::Preprocessor, 1);
                }
                _ => lexer.take(plain, 1),
            }
        }
        '{' => {
            let has_meaning = plain == TokenKind::Normal;
            if !has_meaning || !expand_braces(lexer, may_be_range(lexer), nesting) {
                lexer.take(plain, 1);
            }
        }
        _ => {
            let first = character.len_utf8();
            let length = lexer.rest()[first..]
                .find(|next: char| {
                    SEPARATORS.contains(next)
                        || matches!(next, '$' | '"' | '\'' | '`' | '\\' | '*' | '?' | '[' | '{')
                })
                .map_or(lexer.rest().len(), |end| end + first);
            lexer.take(plain, length);
        }
    }
}

fn quoted(lexer: &mut Lexer<'_>, nesting: usize) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '"' => return lexer.take(TokenKind::String, 1),
            '\\' if lexer.rest()[1..].starts_with(['"', '\\', '$', '`', '\n']) => {
                lexer.take(TokenKind::Type, 2);
            }
            '$' | '`' => {
                if !expansion(lexer, nesting) {
                    lexer.take(TokenKind::String, 1);
                }
            }
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

/// Lex a `$` or backquote expansion. Returns whether there is one.
fn expansion(lexer: &mut Lexer<'_>, nesting: usize) -> bool {
    let rest = lexer.rest();
    if nesting >= MAX_NESTING {
        return false;
    }
    if rest.starts_with('`') {
        lexer.take(TokenKind::Keyword, 1);
        commands(lexer, End::Backquote, nesting + 1);
        if lexer.starts_with("`") {
            lexer.take(TokenKind::Keyword, 1);
        }
        return true;
    }
    let body = &rest[1..];
    if body.starts_with("((") {
        lexer.take(TokenKind::Variable, 3);
        arithmetic(lexer, nesting + 1);
        if lexer.starts_with("))") {
            lexer.take(TokenKind::Variable, 2);
        }
    } else if body.starts_with('(') {
        lexer.take(TokenKind::Variable, 2);
        commands(lexer, End::Parenthesis, nesting + 1);
        if lexer.starts_with(")") {
            lexer.take(TokenKind::Variable, 1);
        }
    } else if body.starts_with('{') {
        parameter(lexer, nesting + 1);
    } else if body.starts_with('\'') {
        ansi_quoted(lexer);
    } else if body.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') {
        let length = body
            .find(|next: char| !(next.is_ascii_alphanumeric() || next == '_'))
            .unwrap_or(body.len());
        lexer.take(TokenKind::Variable, 1 + length);
    } else if body.starts_with(|first: char| {
        first.is_ascii_digit() || matches!(first, '?' | '$' | '!' | '@' | '*' | '#' | '-')
    }) {
        lexer.take(TokenKind::Variable, 2);
    } else {
        return false;
    }
    true
}

fn ansi_quoted(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::String, 2);
    while let Some(character) = lexer.peek() {
        match character {
            '\'' => return lexer.take(TokenKind::String, 1),
            '\\' => {
                let next = lexer.rest()[1..].chars().next().map_or(0, char::len_utf8);
                lexer.take(TokenKind::Type, 1 + next);
            }
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

/// Lex `${...}`.
fn parameter(lexer: &mut Lexer<'_>, nesting: usize) {
    lexer.take(TokenKind::Variable, 2);
    if lexer.rest()[..].starts_with(['#', '!']) && !lexer.rest()[1..].starts_with('}') {
        lexer.take(TokenKind::Operator, 1);
    }
    let name = lexer.span(|next| next.is_ascii_alphanumeric() || matches!(next, '_' | '@' | '*'));
    lexer.take(TokenKind::Variable, name);
    if lexer.starts_with("[@]") || lexer.starts_with("[*]") {
        lexer.take(TokenKind::Operator, 3);
    } else if lexer.starts_with("[") {
        subscript(lexer, TokenKind::Operator, nesting);
    }
    let rest = lexer.rest();
    let is_slice = rest.starts_with(':') && !rest[1..].starts_with(['-', '=', '+', '?']);
    let is_replacement = rest.starts_with('/');
    if !rest.starts_with('}') {
        let length = [
            ":-", ":=", ":+", ":?", "//", "/#", "/%", "##", "%%", "^^", ",,", "#", "%", "/", ":",
            "-", "=", "+", "?", "^", ",", "@",
        ]
        .iter()
        .find(|operator| rest.starts_with(**operator))
        .map_or(0, |operator| operator.len());
        lexer.take(TokenKind::Operator, length);
    }
    if is_slice {
        arithmetic(lexer, nesting);
        if lexer.starts_with(":") {
            lexer.take(TokenKind::Operator, 1);
            arithmetic(lexer, nesting);
        }
    }
    let mut in_pattern = is_replacement;
    while let Some(character) = lexer.peek() {
        match character {
            '}' => return lexer.take(TokenKind::Variable, 1),
            '/' if in_pattern => {
                in_pattern = false;
                lexer.take(TokenKind::Operator, 1);
            }
            ' ' | '\t' | '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' => {
                lexer.take_char(TokenKind::Normal);
            }
            '"' | '\'' | '$' | '`' | '\\' | '*' | '?' => {
                word_part(lexer, TokenKind::Normal, nesting);
            }
            _ if in_pattern => lexer.take_char(TokenKind::SpecialString),
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

/// Lex an arithmetic expression up to an unmatched `)` or `]`, a slice's `:`
/// or `}`, or the end of a line.
fn arithmetic(lexer: &mut Lexer<'_>, nesting: usize) {
    arithmetic_until(lexer, nesting, None);
}

/// The same, or up to another character.
fn arithmetic_until(lexer: &mut Lexer<'_>, nesting: usize, end: Option<char>) {
    let mut open = 0_usize;
    while let Some(character) = lexer.peek() {
        match character {
            _ if Some(character) == end => return,
            ')' | ']' if open == 0 => return,
            '}' | '\n' => return,
            ':' if open == 0 && nesting > 0 && !lexer.rest()[1..].starts_with(' ') => return,
            '(' | ')' => {
                open = if character == '(' { open + 1 } else { open - 1 };
                lexer.take(TokenKind::Normal, 1);
            }
            ';' => {
                // `let` ends here, a `for` header goes on.
                let in_header = lexer
                    .nearby_line()
                    .find("))")
                    .is_some_and(|end| !lexer.rest()[..end].contains(['\n', '(', '$', '"']));
                if !in_header {
                    return;
                }
                lexer.take(TokenKind::Keyword, 1);
            }
            '&' if lexer.starts_with("&&") => lexer.take(TokenKind::Keyword, 2),
            '|' if lexer.starts_with("||") => lexer.take(TokenKind::Keyword, 2),
            '0'..='9' => {
                let length = lexer.span(|next| next.is_ascii_alphanumeric());
                lexer.take(TokenKind::Number, length);
            }
            '$' | '`' => {
                if !expansion(lexer, nesting) {
                    lexer.take(TokenKind::Operator, 1);
                }
            }
            '"' | '\'' => word_part(lexer, TokenKind::Normal, nesting),
            _ if character.is_ascii_alphabetic() || character == '_' => {
                let length = lexer.span(|next| next.is_ascii_alphanumeric() || next == '_');
                lexer.take(TokenKind::Variable, length);
            }
            _ if "+-*/%=<>!&|^~?:,".contains(character) => {
                lexer.take(TokenKind::Operator, 1);
            }
            _ => lexer.take_char(TokenKind::Normal),
        }
    }
}

/// Lex a redirection operator with a file descriptor or here-document word.
fn redirection(lexer: &mut Lexer<'_>) -> Option<HereDocument> {
    let rest = lexer.rest();
    if rest.starts_with("<<<") {
        lexer.take(TokenKind::Operator, 3);
        return None;
    }
    if let Some(after) = rest.strip_prefix("<<") {
        let is_indented = after.starts_with('-');
        let blanks = after[usize::from(is_indented)..]
            .bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count();
        let start = 2 + usize::from(is_indented) + blanks;
        let word_length = rest[start..]
            .find(|next: char| SEPARATORS.contains(next))
            .unwrap_or(rest.len() - start);
        let written = &rest[start..start + word_length];
        lexer.take(TokenKind::Operator, start + word_length);
        if written.is_empty() {
            return None;
        }
        return Some(HereDocument {
            word: written.replace(['\'', '"', '\\'], ""),
            is_literal: written.contains(['\'', '"', '\\']),
            is_indented,
        });
    }
    let length = [">>", ">&", "<&", ">|", "<>", "<(", ">("]
        .iter()
        .find(|operator| rest.starts_with(**operator))
        .map_or(1, |operator| operator.len());
    let duplicates = rest[1..].starts_with('&');
    lexer.take(TokenKind::Operator, length);
    if duplicates {
        let length = lexer.span(|next| next.is_ascii_digit() || next == '-');
        lexer.take(TokenKind::Number, length);
    }
    None
}

fn here_document(lexer: &mut Lexer<'_>, document: &HereDocument, nesting: usize) {
    while !lexer.rest().is_empty() {
        let length = lexer.line_length();
        let line = &lexer.rest()[..length];
        let candidate = if document.is_indented {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if candidate == document.word {
            return lexer.take(TokenKind::Operator, length);
        }
        if document.is_literal {
            lexer.take(TokenKind::String, length);
        } else {
            let end = lexer.position + length;
            while lexer.position < end {
                match lexer.peek() {
                    Some('$' | '`') if expansion(lexer, nesting) => {}
                    Some('\\') => {
                        let next = lexer.rest()[1..].chars().next();
                        let escaped = next.filter(|next| *next != '\n');
                        lexer.take(TokenKind::Type, 1 + escaped.map_or(0, char::len_utf8));
                    }
                    _ => lexer.take_char(TokenKind::String),
                }
            }
        }
        if lexer.starts_with("\n") {
            lexer.take(TokenKind::String, 1);
        }
    }
}
