//! reStructuredText.
use super::TokenKind::{Function, Keyword, Normal, Number, Tag, Type};
use super::table::{Go, Grammar, context, embed, look, rule};
use super::{Lexer, TokenKind};

/// Inline markup ends only before one of these characters or the end of a line.
macro_rules! before_end {
    ($pattern:literal) => {
        concat!("(", $pattern, r##")(?:[\s!"'),./:;>?\\\]}-]|$)"##)
    };
}

pub(super) static REST: Grammar = Grammar::new(&[
    context(
        "line",
        Normal,
        &[
            rule(r"^\.\. code(?:-block)?::.*", Type).enter("literal block"),
            rule(r"^\s*\.\. __:", Type).enter("text"),
            rule(
                r"^\s*\.\. (?:\[(?:\*|#|#?[\w.:+-]+)\]|_[^:\\`]+(?::[^:\\`\s]+)*:|\|[^|]+\|\s+[\w.-]+(?::[\w.-]+)*::) ",
                Type,
            )
            .enter("text"),
            rule(r"^\s*\.\. _[^:\\`]+(?::[^:\\`\s]+)*:$", Type).enter("text"),
            rule(r"^\s*\.\. [\w.-]+(?::[\w.-]+)*::(?: |$)", Type).enter("text"),
            rule(r"^\s+__ ", Type).enter("text"),
            embed(comment_length, comment),
            look(r"^\s*::$", Go::Enter("text")),
            look(r"^\s*:(?:\\.|[^:\\])*:(?:\s|$)", Go::Enter("field")),
            look("", Go::Enter("text")),
        ],
    ),
    context(
        "field",
        Normal,
        &[
            rule(r"\s+", Normal),
            rule(r"(:(?:\\.|[^:\\])*:)(?:\s|$)", Function).swap("text"),
        ],
    )
    .otherwise(Go::Swap("text")),
    context(
        "text",
        Normal,
        &[
            rule("::$", Type).swap("literal block"),
            // Emphasis does not stand out, but nothing else is marked in it.
            rule(before_end!(r"\*\S.*?\*"), Normal).whole(),
            rule(before_end!(r"``[^\s].*?``"), Type),
            rule(before_end!("_`.+?`"), Function),
            rule(before_end!("`[^ ].*?`__?"), Tag),
            rule(before_end!(r"\[[\w.:+-]+\]_"), Tag),
            rule(before_end!(r"\|[^ ].*?\|"), Function),
            rule(r"(:[\w.:+-]+:)`", Keyword).enter("text with a role"),
            rule(r"(`[^ ].*?`):[\w.+-]+:", Number).enter("role"),
            rule(before_end!("`[^ ].*?`"), Number),
            rule(
                r#"\b((?:https?|ftp)://(?:[^\s">)`]*[^\s"'()*,.:;?!\\\]}<>`~]))(?:[!"'()*,.:;?\\\]}]*(?:\s|$)|\))"#,
                Tag,
            ),
            rule(before_end!(r"\b\w+_"), Tag),
        ],
    )
    .line_end(Go::Leave(1)),
    context("text with a role", Number, &[rule("`[^`]*`?", Number).leave()]),
    context("role", Normal, &[rule(r":[\w.+-]+:", Keyword).leave()]),
    // Empty lines before the block belong to it.
    context(
        "literal block",
        Normal,
        &[embed(literal_length, literal).leave()],
    )
    .otherwise(Go::Leave(1)),
]);

/// The length of the lines at the start of the text that are empty or start
/// with an indentation, without the line end after them.
fn block_length(text: &str, indent: &str) -> usize {
    let mut length = 0;
    let mut position = 0;
    for line in text.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        if content.starts_with(indent) && !(content.is_empty() && indent.is_empty()) {
            length = position + content.len();
        } else if !content.is_empty() || indent.is_empty() {
            break;
        }
        position += line.len();
    }
    length
}

/// How much further than a comment starts its other lines start.
const COMMENT_INDENT: &str = "   ";

fn comment_length(text: &str) -> usize {
    let line = text.split('\n').next().unwrap_or_default();
    let mark = line.trim_start();
    if !(mark == ".." || mark.starts_with("..") && mark[2..].starts_with(char::is_whitespace)) {
        return 0;
    }
    let indent = line[..line.len() - mark.len()].to_owned() + COMMENT_INDENT;
    let others = text.get(line.len() + 1..).unwrap_or_default();
    match block_length(others, &indent) {
        0 => line.len(),
        length => line.len() + 1 + length,
    }
}

fn comment(lexer: &mut Lexer<'_>) {
    lexer.comment(lexer.line_length());
    let first = &lexer.source[..lexer.position];
    let indent = first.len() - first.trim_start().len() + COMMENT_INDENT.len();
    while !lexer.rest().is_empty() {
        lexer.take(TokenKind::Normal, 1);
        let length = lexer.line_length();
        if length > 0 {
            lexer.take(TokenKind::Type, indent);
            lexer.comment(length - indent);
        }
    }
}

/// The length of the block of literal text whose first line starts the text.
fn literal_length(text: &str) -> usize {
    let first = text.split('\n').next().unwrap_or_default();
    block_length(text, &first[..first.len() - first.trim_start().len()])
}

fn literal(lexer: &mut Lexer<'_>) {
    while !lexer.rest().is_empty() {
        lexer.take(TokenKind::Type, lexer.line_length());
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}
