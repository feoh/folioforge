//! XML.
use super::{Lexer, TokenKind};

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '.' | ':')
}

pub(super) fn run(lexer: &mut Lexer<'_>) {
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("<!--") {
            comment(lexer);
        } else if lexer.starts_with("<![CDATA[") {
            lexer.take(TokenKind::BaseN, "<![CDATA[".len());
            let end = lexer.position + lexer.length_through(0, "]]>");
            let closes = lexer.source[..end].ends_with("]]>");
            let text = end - lexer.position - if closes { 3 } else { 0 };
            lexer.take(TokenKind::Normal, text);
            lexer.take(TokenKind::BaseN, end - lexer.position);
        } else if lexer.starts_with("<?") {
            processing_instruction(lexer);
        } else if lexer.starts_with("<!") {
            declaration(lexer);
        } else if character == '<' {
            tag(lexer);
        } else if character == '&' {
            entity(lexer);
        } else {
            lexer.take_span(TokenKind::Normal, |character| {
                !matches!(character, '<' | '&')
            });
        }
    }
}

pub(super) fn comment(lexer: &mut Lexer<'_>) {
    let end = lexer.position + lexer.length_through(4, "-->");
    lexer.comment(4);
    while lexer.position < end {
        let rest = &lexer.source[lexer.position..end];
        match rest.find("--").filter(|index| &rest[*index..] != "-->") {
            Some(index) => {
                lexer.comment(index);
                lexer.take(TokenKind::Error, 2);
            }
            None => lexer.comment(rest.len()),
        }
    }
}

pub(super) fn entity(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let length = rest[1..]
        .find(|character: char| !character.is_ascii_alphanumeric() && character != '#')
        .filter(|length| *length > 0 && rest[1 + length..].starts_with(';'));
    match length {
        Some(length) => lexer.take(TokenKind::Number, length + 2),
        None => lexer.take(TokenKind::Error, 1),
    }
}

/// An attribute value, whose entities stand out.
pub(super) fn quoted(lexer: &mut Lexer<'_>, quote: char) {
    lexer.take(TokenKind::String, 1);
    while let Some(character) = lexer.peek() {
        match character {
            '&' => entity(lexer),
            '\n' => lexer.take(TokenKind::Normal, 1),
            _ if character == quote => return lexer.take(TokenKind::String, 1),
            _ => lexer.take_span(TokenKind::String, |character| {
                character != quote && !matches!(character, '&' | '\n')
            }),
        }
    }
}

fn processing_instruction(lexer: &mut Lexer<'_>) {
    let is_declaration = lexer.starts_with("<?xml ");
    let name = 2 + lexer.rest()[2..]
        .find(|character| !is_name(character))
        .unwrap_or(lexer.rest().len() - 2);
    lexer.take(TokenKind::Function, name);
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("?>") {
            return lexer.take(TokenKind::Function, 2);
        }
        if is_declaration && matches!(character, '"' | '\'') {
            quoted(lexer, character);
        } else if is_declaration && (is_name(character) || character == '=') {
            lexer.take_span(TokenKind::Other, |character| {
                is_name(character) || character == '='
            });
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn declaration(lexer: &mut Lexer<'_>) {
    let keyword = 2 + lexer.rest()[2..]
        .find(|character| !is_name(character))
        .unwrap_or(lexer.rest().len() - 2);
    let is_document_type = lexer.starts_with("<!DOCTYPE");
    lexer.take(TokenKind::Type, keyword);
    lexer.take_span(TokenKind::Normal, char::is_whitespace);
    lexer.take_span(TokenKind::Type, is_name);
    let mut in_subset = false;
    while let Some(character) = lexer.peek() {
        if lexer.starts_with("<!--") {
            comment(lexer);
        } else if in_subset && lexer.starts_with("<!") {
            // Only markup declarations are inside, and they do not nest.
            let keyword = 2 + lexer.rest()[2..]
                .find(|character| !is_name(character))
                .unwrap_or(lexer.rest().len() - 2);
            lexer.take(TokenKind::Type, keyword);
            lexer.take_span(TokenKind::Normal, char::is_whitespace);
            lexer.take_span(TokenKind::Type, is_name);
            while let Some(character) = lexer.peek() {
                match character {
                    '>' => {
                        lexer.take(TokenKind::Type, 1);
                        break;
                    }
                    '"' | '\'' => quoted(lexer, character),
                    _ => lexer.take_char(TokenKind::Normal),
                }
            }
        } else if is_document_type && character == '[' {
            in_subset = true;
            lexer.take(TokenKind::Type, 1);
        } else if in_subset && lexer.starts_with("]>") {
            return lexer.take(TokenKind::Type, 2);
        } else if !in_subset && character == '>' {
            return lexer.take(TokenKind::Type, 1);
        } else {
            lexer.take_char(TokenKind::Normal);
        }
    }
}

fn tag(lexer: &mut Lexer<'_>) {
    let open = if lexer.starts_with("</") { 2 } else { 1 };
    let name = lexer.rest()[open..]
        .find(|character| !is_name(character))
        .unwrap_or(lexer.rest().len() - open);
    if name == 0 {
        return lexer.take(TokenKind::Error, 1);
    }
    lexer.take(TokenKind::Normal, open);
    lexer.take(TokenKind::Keyword, name);
    while let Some(character) = lexer.peek() {
        match character {
            '>' => return lexer.take(TokenKind::Normal, 1),
            '<' => return,
            '"' | '\'' => quoted(lexer, character),
            '=' => lexer.take(TokenKind::Other, 1),
            _ if is_name(character) => lexer.take_span(TokenKind::Other, is_name),
            '/' => lexer.take(TokenKind::Normal, 1),
            _ if character.is_whitespace() => lexer.take_char(TokenKind::Normal),
            _ => lexer.take_char(TokenKind::Error),
        }
    }
}
