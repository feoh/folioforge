//! Differences between files.
use super::{Lexer, TokenKind};

pub(super) fn run(lexer: &mut Lexer<'_>) {
    let mut follows_command = false;
    while !lexer.rest().is_empty() {
        let line = &lexer.rest()[..lexer.line_length()];
        let next = lexer.rest().get(line.len() + 1..).unwrap_or_default();
        let is_command = line.starts_with(|character: char| character.is_ascii_digit())
            && line.contains(['a', 'c', 'd'])
            && line.chars().all(|character| {
                character.is_ascii_digit() || matches!(character, ',' | 'a' | 'c' | 'd')
            });
        let kind = if line.starts_with("@@")
            || line == "***************"
            || is_command
            || line.starts_with("+++")
            || (follows_command && line.starts_with("--- ") && next.starts_with("+++"))
        {
            TokenKind::Type
        } else if ["diff", "Only in ", "***", "====", "---"]
            .iter()
            .any(|start| line.starts_with(start))
        {
            TokenKind::Keyword
        } else if line.starts_with(['-', '<', '!']) {
            TokenKind::String
        } else if line.starts_with(['+', '>']) {
            TokenKind::Variable
        } else {
            TokenKind::Normal
        };
        follows_command |= line.starts_with("diff");
        lexer.take(kind, line.len());
        lexer.take(TokenKind::Normal, usize::from(!lexer.rest().is_empty()));
    }
}
