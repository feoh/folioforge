//! The RTF token stream: groups, control words, control symbols and text.
use crate::registry::FormatError;
use std::rc::Rc;

use super::FORMAT;

const MAX_GROUP_DEPTH: usize = 512;

#[derive(Clone, Debug)]
pub(super) enum Token<'a> {
    /// A group whose contents are the following tokens up to index `end`.
    Group {
        end: usize,
    },
    Word(&'a str, Option<i64>),
    Symbol(char),
    Text(Rc<str>),
    Byte(u8),
    Binary(Rc<[u8]>),
}

/// Split a document into tokens. Everything after a group that starts with
/// `\rtf1` is ignored, as is what follows a closing brace that has no opening
/// one.
pub(super) fn tokenize<'a>(text: &'a str) -> Result<Vec<Token<'a>>, FormatError> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'{' => {
                if open.len() >= MAX_GROUP_DEPTH {
                    return Err(FormatError::new(
                        FORMAT,
                        format!("group nesting exceeds the limit of {MAX_GROUP_DEPTH}"),
                    ));
                }
                open.push(tokens.len());
                tokens.push(Token::Group { end: 0 });
                index += 1;
            }
            b'}' => {
                let Some(start) = open.pop() else {
                    break;
                };
                tokens[start] = Token::Group { end: tokens.len() };
                index += 1;
                // What follows a complete document is not part of it.
                let is_document =
                    matches!(tokens.get(start + 1), Some(Token::Word("rtf", Some(_))));
                if open.is_empty() && is_document {
                    break;
                }
            }
            b'\r' | b'\n' => index += 1,
            b'\\' => match control(text, index)? {
                Some((token, next)) => {
                    tokens.push(token);
                    index = next;
                }
                None => {
                    index = bytes.len();
                }
            },
            _ => {
                let mut run = String::new();
                // A line end in the source is not part of the text.
                while !matches!(bytes.get(index), None | Some(b'{' | b'}' | b'\\')) {
                    let length = text[index..]
                        .find(['{', '}', '\\', '\r', '\n'])
                        .unwrap_or(text.len() - index);
                    run.push_str(&text[index..index + length]);
                    index += length;
                    index += ascii_run(&bytes[index..], |byte| matches!(byte, b'\r' | b'\n'));
                }
                tokens.push(Token::Text(run.into()));
            }
        }
    }
    if !open.is_empty() {
        return Err(FormatError::new(FORMAT, "unexpected end of input"));
    }
    Ok(tokens)
}

/// The control at `start`, which is a backslash, and the index after it.
fn control(text: &str, start: usize) -> Result<Option<(Token<'_>, usize)>, FormatError> {
    let bytes = text.as_bytes();
    let Some(symbol) = text[start + 1..].chars().next() else {
        return Ok(None);
    };
    if symbol == '\'' {
        let digit = |offset: usize| {
            let byte = bytes.get(start + offset).copied();
            byte.and_then(|byte| char::from(byte).to_digit(16))
                .ok_or_else(|| FormatError::new(FORMAT, "invalid hexadecimal character"))
        };
        let value = digit(2)? * 16 + digit(3)?;
        return Ok(Some((Token::Byte(value as u8), start + 4)));
    }
    if !symbol.is_ascii_alphabetic() {
        return Ok(Some((Token::Symbol(symbol), start + 1 + symbol.len_utf8())));
    }
    let word_end = start + 1 + ascii_run(&bytes[start + 1..], u8::is_ascii_alphabetic);
    let word = &text[start + 1..word_end];
    let negative = bytes.get(word_end) == Some(&b'-');
    let digits = word_end + usize::from(negative);
    let digits_end = digits + ascii_run(&bytes[digits..], u8::is_ascii_digit);
    let (parameter, mut end) = if digits_end > digits {
        let value = bytes[digits..digits_end].iter().fold(0i64, |value, byte| {
            value.wrapping_mul(10).wrapping_add(i64::from(byte - b'0'))
        });
        let value = if negative {
            value.wrapping_neg()
        } else {
            value
        };
        (Some(value), digits_end)
    } else {
        (None, word_end + usize::from(negative))
    };
    if bytes.get(end) == Some(&b' ') {
        end += 1;
    }
    if word == "bin" {
        let length = usize::try_from(parameter.unwrap_or(0)).unwrap_or(0);
        // The document is decoded text by now, so one byte of data is one character.
        let mut characters = text[end..].char_indices();
        let data: Rc<[u8]> = characters
            .by_ref()
            .take(length)
            .map(|(_, character)| character as u32 as u8)
            .collect();
        if data.len() < length {
            return Err(FormatError::new(FORMAT, "unexpected end of input"));
        }
        let stop = characters
            .next()
            .map_or(text.len(), |(offset, _)| end + offset);
        return Ok(Some((Token::Binary(data), stop)));
    }
    Ok(Some((Token::Word(word, parameter), end)))
}

fn ascii_run(bytes: &[u8], accept: impl Fn(&u8) -> bool) -> usize {
    bytes.iter().take_while(|byte| accept(byte)).count()
}
