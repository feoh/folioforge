//! HTML with the style sheets and scripts inside it.
use super::{Lexer, TokenKind, css, javascript, xml};

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '.' | ':')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("<!--") {
            xml::comment(lexer);
        } else if lexer.starts_with("<!") {
            let length = lexer.span(|character| !character.is_whitespace() && character != '>');
            lexer.take(TokenKind::Type, length);
            while let Some(character) = lexer.peek().filter(|character| *character != '>') {
                if matches!(character, '"' | '\'') {
                    xml::quoted(lexer, character);
                } else {
                    lexer.take_char(TokenKind::Normal);
                }
            }
            let closes = lexer.starts_with(">");
            lexer.take(TokenKind::Type, usize::from(closes));
        } else if character == '<' {
            tag(lexer);
        } else if character == '&' {
            xml::entity(lexer);
        } else {
            lexer.take_span(TokenKind::Normal, |character| {
                !matches!(character, '<' | '&')
            });
        }
    }
}

fn tag(lexer: &mut Lexer<'_>) {
    let is_end = lexer.starts_with("</");
    let open = if is_end { 2 } else { 1 };
    let name = lexer.rest()[open..]
        .find(|character| !is_name(character))
        .unwrap_or(lexer.rest().len() - open);
    if !lexer.rest()[open..].starts_with(|first: char| first.is_ascii_alphabetic()) {
        return lexer.take(TokenKind::Error, 1);
    }
    lexer.take(TokenKind::Type, open);
    let element = lexer.rest()[..name].to_ascii_lowercase();
    lexer.take(TokenKind::Keyword, name);
    let mut expects_value = false;
    while let Some(character) = lexer.peek() {
        match character {
            '>' => {
                lexer.take(TokenKind::Type, 1);
                break;
            }
            '<' => return,
            '/' if lexer.starts_with("/>") => {
                return lexer.take(TokenKind::Type, 2);
            }
            '"' | '\'' if expects_value => {
                expects_value = false;
                xml::quoted(lexer, character);
            }
            '=' => {
                expects_value = true;
                lexer.take(TokenKind::Operator, 1);
            }
            '\n' => lexer.take(TokenKind::Normal, 1),
            _ if expects_value && !character.is_whitespace() => {
                expects_value = false;
                lexer.take_span(TokenKind::String, |character| {
                    !character.is_whitespace() && !matches!(character, '>' | '<')
                });
            }
            _ if character.is_whitespace() => {
                let spaces = lexer.span(|character| matches!(character, ' ' | '\t' | '\r'));
                let introduces_name = !expects_value
                    && lexer.rest()[spaces..]
                        .starts_with(|next: char| is_name(next) || next == '/');
                lexer.take(
                    if introduces_name {
                        TokenKind::Other
                    } else {
                        TokenKind::Normal
                    },
                    spaces.max(character.len_utf8()),
                );
            }
            _ if is_name(character) => lexer.take_span(TokenKind::Other, is_name),
            _ => lexer.take_char(TokenKind::Error),
        }
    }
    if is_end || !matches!(element.as_str(), "script" | "style") {
        return;
    }
    let end = lexer
        .rest()
        .match_indices("</")
        .map(|(index, _)| index)
        .find(|index| {
            lexer.rest()[index + 2..]
                .get(..element.len())
                .is_some_and(|name| name.eq_ignore_ascii_case(&element))
        })
        .unwrap_or(lexer.rest().len());
    let mut inner = lexer.inner(&lexer.rest()[..end]);
    if element == "style" {
        css::run(&mut inner);
    } else {
        javascript::run(&mut inner, false);
    }
    for token in inner.tokens {
        lexer.take(token.kind, token.text.len());
    }
}
