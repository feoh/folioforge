//! CMake, where the command decides which arguments stand out.
use super::{Lexer, TokenKind, is_word_character};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Words by what they are. In patterns, a star is any part of a name.
struct Names {
    control: HashSet<&'static str>,
    commands: HashSet<&'static str>,
    packages: HashSet<&'static str>,
    modules: HashSet<&'static str>,
    variables: Patterns,
    old_variables: Patterns,
    properties: Patterns,
    generator_words: HashSet<&'static str>,
    arguments: HashMap<&'static str, HashSet<&'static str>>,
}

#[derive(Default)]
struct Patterns {
    names: HashSet<&'static str>,
    /// Patterns with a star, as the text before and after it.
    open: Vec<(&'static str, &'static str)>,
}

impl Patterns {
    fn contains(&self, word: &str) -> bool {
        self.names.contains(word)
            || self.open.iter().any(|(start, end)| {
                word.len() > start.len() + end.len()
                    && word.starts_with(start)
                    && word.ends_with(end)
            })
    }
}

fn names() -> &'static Names {
    static NAMES: OnceLock<Names> = OnceLock::new();
    NAMES.get_or_init(|| {
        let lines = include_str!("cmake_words.txt")
            .lines()
            .filter_map(|line| line.split_once(": "))
            .collect::<HashMap<_, _>>();
        let words = |key: &str| {
            lines
                .get(key)
                .map(|list| list.split(' ').collect::<HashSet<_>>())
                .unwrap_or_default()
        };
        let patterns = |names: &str, open: &str| Patterns {
            names: words(names),
            open: words(open)
                .into_iter()
                .filter_map(|pattern| {
                    let (start, rest) = pattern.split_once('*')?;
                    Some((start, rest.rsplit('*').next().unwrap_or(rest)))
                })
                .collect(),
        };
        Names {
            control: words("control"),
            commands: words("commands"),
            packages: words("packages"),
            modules: words("modules"),
            variables: patterns("variables", "variable-patterns"),
            old_variables: patterns("old-variables", "old-variable-patterns"),
            properties: patterns("target-properties", "property-patterns"),
            generator_words: words("generator-words"),
            arguments: lines
                .iter()
                .filter_map(|(key, list)| {
                    Some((key.strip_prefix("in ")?, list.split(' ').collect()))
                })
                .collect(),
        }
    })
}

/// Whether the next words name a target.
#[derive(Clone, Copy, PartialEq)]
enum Targets {
    No,
    Next,
    All,
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        if character == '#' {
            comment(lexer);
        } else if character.is_ascii_alphabetic() || character == '_' {
            command(lexer);
        } else if character == '"' {
            // An argument that a quote cut in two.
            quoted(lexer);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn comment(lexer: &mut Lexer<'_>) {
    let length =
        bracket_length(&lexer.rest()[1..]).map_or_else(|| lexer.line_length(), |length| length + 1);
    lexer.comment(length);
}

/// The length of `[[text]]` or `[=[text]=]` at the start of the text.
fn bracket_length(text: &str) -> Option<usize> {
    let inner = text.strip_prefix('[')?;
    let equals = inner.len() - inner.trim_start_matches('=').len();
    if !inner[equals..].starts_with('[') {
        return None;
    }
    let open = equals + 2;
    let mut start = open;
    while let Some(index) = text[start..].find(']') {
        let rest = &text[start + index + 1..];
        let marks = rest.len() - rest.trim_start_matches('=').len();
        if marks == equals && rest[marks..].starts_with(']') {
            return Some(start + index + equals + 2);
        }
        start += index + 1 + marks;
    }
    Some(text.len())
}

fn command(lexer: &mut Lexer<'_>) {
    let names = names();
    let length =
        lexer.span(|character| is_word_character(character) || matches!(character, '.' | '-'));
    let spaces = lexer.rest()[length..]
        .find(|character| !matches!(character, ' ' | '\t'))
        .unwrap_or(0);
    let name = lexer.rest()[..length].to_ascii_lowercase();
    let name = name.as_str();
    let kind = if names.control.contains(name) {
        TokenKind::ControlFlow
    } else if names.commands.contains(name) {
        TokenKind::Keyword
    } else {
        TokenKind::Function
    };
    let opens = lexer.rest()[length + spaces..].starts_with('(');
    if kind == TokenKind::Function && opens {
        lexer.take(kind, length + spaces);
    } else {
        lexer.take(kind, length);
        lexer.take(TokenKind::Normal, if opens { spaces } else { 0 });
    }
    if opens {
        arguments(lexer, name);
    }
}

fn arguments(lexer: &mut Lexer<'_>, command: &str) {
    let names = names();
    let mut targets = match command {
        "set_target_properties" | "add_dependencies" => Targets::All,
        "add_custom_target" | "add_executable" | "add_library" => Targets::Next,
        _ if command.starts_with("target_") => Targets::Next,
        _ => Targets::No,
    };
    let known = names.arguments.get(match command {
        "elseif" => "if",
        _ => command,
    });
    let takes_properties = matches!(
        command,
        "set_target_properties" | "get_target_property" | "get_property" | "set_property"
    );
    let mut follows_properties = command == "get_target_property";
    let mut depth = 0usize;
    while let Some(character) = lexer.peek() {
        let rest = lexer.rest();
        match character {
            '(' => {
                depth += 1;
                lexer.take(TokenKind::Normal, 1);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                lexer.take(TokenKind::Normal, 1);
                if depth == 0 {
                    return;
                }
            }
            '#' => comment(lexer),
            '"' => {
                quoted(lexer);
                if targets == Targets::Next {
                    targets = Targets::No;
                }
            }
            '[' => match bracket_length(rest) {
                Some(length) => lexer.take(TokenKind::String, length),
                None => lexer.take(TokenKind::Normal, 1),
            },
            '\\' => {
                let length = escape_length(rest);
                lexer.take(
                    if length > 1 {
                        TokenKind::SpecialChar
                    } else {
                        TokenKind::Normal
                    },
                    length,
                );
            }
            _ if character.is_whitespace() => {
                lexer.take_span(TokenKind::Normal, char::is_whitespace)
            }
            _ if reference(lexer) => {
                if targets == Targets::Next {
                    targets = Targets::No;
                }
            }
            _ => {
                let argument = if starts_argument(lexer) {
                    &rest[..argument_length(rest)]
                } else {
                    ""
                };
                if !argument.is_empty() {
                    let named = targets;
                    if targets == Targets::Next {
                        targets = Targets::No;
                    }
                    if known.is_some_and(|known| known.contains(argument))
                        || (follows_properties && names.properties.contains(argument))
                        || is_policy(argument)
                    {
                        lexer.take(TokenKind::Tag, argument.len());
                        follows_properties |=
                            takes_properties && matches!(argument, "PROPERTY" | "PROPERTIES");
                        targets = match argument {
                            "TARGETS" => Targets::All,
                            "TARGET" | "ALIAS" => Targets::Next,
                            _ => Targets::No,
                        };
                        continue;
                    }
                    if (named != Targets::No || argument.contains("::")) && is_target(argument) {
                        lexer.take(TokenKind::BaseN, argument.len());
                        continue;
                    }
                    if (command == "find_package" && names.packages.contains(argument))
                        || (command == "include" && names.modules.contains(argument))
                    {
                        lexer.take(TokenKind::Import, argument.len());
                        continue;
                    }
                    if argument.to_ascii_lowercase().ends_with("-notfound") {
                        lexer.take(TokenKind::Tag, argument.len());
                        continue;
                    }
                }
                word(lexer);
            }
        }
    }
}

/// A part of an argument that is not one of the words of its command.
fn word(lexer: &mut Lexer<'_>) {
    let word = lexer.word();
    if word.is_empty() {
        return lexer.take_char(TokenKind::Normal);
    }
    if let Some(length) = version_length(lexer) {
        return lexer.take(TokenKind::Type, length);
    }
    let kind = if lexer
        .previous()
        .is_some_and(|character| is_word_character(character) || character == '.')
    {
        TokenKind::Normal
    } else if is_truth(word) {
        TokenKind::Tag
    } else {
        variable_kind(word)
    };
    lexer.take(kind, word.len());
}

fn starts_argument(lexer: &Lexer<'_>) -> bool {
    lexer.previous().is_none_or(|character| {
        character.is_whitespace() || matches!(character, '(' | ')' | ';' | '"')
    })
}

fn is_policy(argument: &str) -> bool {
    argument
        .strip_prefix("CMP")
        .is_some_and(|number| number.len() == 4 && number.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The length of an argument without quotes up to the next separator.
fn argument_length(text: &str) -> usize {
    text.find(|character: char| {
        character.is_whitespace() || matches!(character, '(' | ')' | '"' | '#' | '$' | '\\' | ';')
    })
    .unwrap_or(text.len())
}

fn is_target(argument: &str) -> bool {
    argument
        .chars()
        .all(|character| is_word_character(character) || matches!(character, '-' | '.' | '+' | ':'))
}

fn variable_kind(word: &str) -> TokenKind {
    let names = names();
    if names.variables.contains(word) {
        TokenKind::Number
    } else if word.starts_with('_') || names.old_variables.contains(word) {
        TokenKind::Variable
    } else {
        TokenKind::Normal
    }
}

fn is_truth(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "true" | "on" | "yes" | "y" | "false" | "off" | "no" | "n" | "ignore" | "notfound"
    )
}

/// The length of numbers with one character between them, such as `3.20`.
fn version_length(lexer: &Lexer<'_>) -> Option<usize> {
    if lexer.previous().is_some_and(is_word_character) {
        return None;
    }
    let bytes = lexer.nearby_line().as_bytes();
    let digits = |start: usize| {
        bytes[start.min(bytes.len())..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let is_end = |end: usize| !lexer.peek_at(end).is_some_and(is_word_character);
    let mut end = digits(0);
    let mut found = None;
    while end > 0 && bytes.get(end).is_some_and(u8::is_ascii) && !bytes[end].is_ascii_alphanumeric()
    {
        let length = digits(end + 1);
        if length == 0 {
            break;
        }
        end += 1 + length;
        if is_end(end) {
            found = Some(end);
        }
    }
    found
}

fn escape_length(text: &str) -> usize {
    match text[1..].chars().next() {
        Some('"' | '$' | '\\' | 'n' | 'r' | 't') => 2,
        _ => 1,
    }
}

fn quoted(lexer: &mut Lexer<'_>) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '"' => return lexer.take(TokenKind::String, 1),
            '\\' => {
                let length = escape_length(lexer.rest());
                lexer.take(
                    if length > 1 {
                        TokenKind::SpecialChar
                    } else {
                        TokenKind::String
                    },
                    length,
                );
            }
            _ if reference(lexer) => {}
            _ => lexer.take_char(TokenKind::String),
        }
    }
}

/// Take a reference to a variable or a generator expression, if there is one.
fn reference(lexer: &mut Lexer<'_>) -> bool {
    let rest = lexer.rest();
    if rest.starts_with("$<") {
        generator(lexer);
        return true;
    }
    if let Some(length) = at_reference_length(rest) {
        lexer.take(TokenKind::BaseN, length);
        return true;
    }
    let environment = ["$ENV{", "$CACHE{", "ENV{", "CACHE{"]
        .iter()
        .find(|open| rest.starts_with(**open));
    if let Some(open) = environment
        .filter(|open| open.starts_with('$') || !lexer.previous().is_some_and(is_word_character))
    {
        nested(lexer, open.len(), TokenKind::Float);
        return true;
    }
    if rest.starts_with("${") {
        nested(lexer, 2, TokenKind::Number);
        return true;
    }
    false
}

fn at_reference_length(text: &str) -> Option<usize> {
    let inner = text.strip_prefix('@')?;
    let length = inner.find(|character: char| !is_word_character(character))?;
    (length > 0 && inner[length..].starts_with('@')).then_some(length + 2)
}

/// Take `${...}` with the references inside it.
fn nested(lexer: &mut Lexer<'_>, open: usize, kind: TokenKind) {
    lexer.take(kind, open);
    let mut kinds = vec![kind];
    let outer = kind;
    while let (Some(character), Some(kind)) = (lexer.peek(), kinds.last().copied()) {
        if character == '}' {
            lexer.take(kind, 1);
            kinds.pop();
        } else if lexer.starts_with("${") {
            lexer.take(TokenKind::Number, 2);
            kinds.push(TokenKind::Number);
        } else if !is_word_character(character) && !matches!(character, '.' | '-' | '/' | '+') {
            // A reference that never ends.
            return;
        } else if lexer.source[..lexer.position].ends_with('}') && is_word_character(character) {
            let length = lexer.span(is_word_character);
            let word = &lexer.rest()[..length];
            let kind = if word.starts_with('_') {
                TokenKind::Variable
            } else {
                outer
            };
            lexer.take(kind, length);
        } else {
            lexer.take_char(kind);
        }
    }
}

fn generator(lexer: &mut Lexer<'_>) {
    let names = names();
    let mut depth = 0usize;
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("$<") {
            depth += 1;
            lexer.take(TokenKind::Tag, 2);
            let word = lexer.word();
            if names.generator_words.contains(word) {
                lexer.take(TokenKind::Keyword, word.len());
            }
        } else if character == '>' {
            lexer.take(TokenKind::Tag, 1);
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return;
            }
        } else if !reference(lexer) {
            lexer.take_char(TokenKind::Tag);
        }
    }
}
