//! Hand-written lexers for languages whose token classes the generic grammars
//! get wrong. They cover everyday code and always keep every source byte.

use super::{Token, TokenKind};

mod bash;
mod haskell;
mod json;
mod python;

/// Tokens for a language by its reference name, if it has a lexer here.
pub(super) fn tokenize(language: &str, source: &str) -> Option<Vec<Token>> {
    let mut lexer = Lexer::new(source);
    match language {
        "bash" => bash::run(&mut lexer),
        "haskell" => haskell::run(&mut lexer),
        "json" => json::run(&mut lexer),
        "python" => python::run(&mut lexer),
        _ => return None,
    }
    Some(lexer.tokens)
}

/// Words that stand out in comments.
const ALERTS: &[&str] = &[
    "ALERT",
    "ATTENTION",
    "BUG",
    "CAUTION",
    "DANGER",
    "DEPRECATED",
    "FIXME",
    "HACK",
    "NOTE",
    "NOTICE",
    "SECURITY",
    "TASK",
    "TBD",
    "TEST",
    "TESTING",
    "TODO",
    "WARNING",
    "###",
];

struct Lexer<'s> {
    source: &'s str,
    position: usize,
    tokens: Vec<Token>,
}

impl<'s> Lexer<'s> {
    fn new(source: &'s str) -> Self {
        Self {
            source,
            position: 0,
            tokens: Vec::new(),
        }
    }

    fn rest(&self) -> &'s str {
        &self.source[self.position..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.rest().starts_with(text)
    }

    /// Take `length` bytes as one token.
    fn take(&mut self, kind: TokenKind, length: usize) {
        let text = &self.rest()[..length];
        super::push_token(&mut self.tokens, kind, text);
        self.position += length;
    }

    fn take_char(&mut self, kind: TokenKind) {
        self.take(kind, self.peek().map_or(0, char::len_utf8));
    }

    /// Length of the longest prefix whose characters all match.
    fn span(&self, matches: impl Fn(char) -> bool) -> usize {
        let rest = self.rest();
        rest.find(|character| !matches(character))
            .unwrap_or(rest.len())
    }

    fn word(&self) -> &'s str {
        let length = self.span(|character| character.is_alphanumeric() || character == '_');
        &self.rest()[..length]
    }

    /// Whether only white space precedes the position on its line.
    fn at_line_start(&self) -> bool {
        self.source[..self.position]
            .chars()
            .rev()
            .take_while(|character| *character != '\n')
            .all(char::is_whitespace)
    }

    fn previous(&self) -> Option<char> {
        self.source[..self.position].chars().next_back()
    }

    fn line_length(&self) -> usize {
        self.span(|character| character != '\n')
    }

    /// Take a comment of `length` bytes, one line at a time.
    fn comment(&mut self, length: usize) {
        let end = self.position + length;
        while self.position < end {
            let rest = &self.source[self.position..end];
            if let Some(alert) = ALERTS.iter().find(|alert| {
                let is_word =
                    |character: char| character.is_alphanumeric() || matches!(character, '_' | '#');
                rest.starts_with(**alert)
                    && !self.previous().is_some_and(is_word)
                    && !rest[alert.len()..].starts_with(is_word)
            }) {
                self.take(TokenKind::Alert, alert.len());
                continue;
            }
            let length = rest.find(char::is_whitespace).map_or(rest.len(), |index| {
                index
                    + rest[index..]
                        .find(|character: char| !character.is_whitespace())
                        .unwrap_or(rest.len() - index)
            });
            self.take(TokenKind::Comment, length);
        }
    }
}

fn contains(words: &[&str], word: &str) -> bool {
    words.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::tokenize;

    fn classes(language: &str, source: &str) -> String {
        let tokens = tokenize(language, source).unwrap();
        let text = tokens
            .iter()
            .map(|token| token.text.as_str())
            .collect::<String>();
        assert_eq!(text, source);
        tokens
            .iter()
            .map(|token| match token.kind.html_class() {
                Some(class) => format!("<{class} {}>", token.text),
                None => token.text.clone(),
            })
            .collect()
    }

    // Expected classes were observed with pinned Pandoc 3.14.
    #[test]
    fn token_classes_match_the_reference() {
        for (language, source, expected) in [
            (
                "python",
                "def f(a, b):  # TODO x",
                "<kw def> f(a, b):  <co # ><al TODO><co  x>",
            ),
            (
                "python",
                "x = f'{a!r} \\n' + r'\\d'",
                "x <op => <ss f'><sc {>a<sc !r}><ss  ><ch \\n><ss '> <op +> <vs r'><dv \\d><vs '>",
            ),
            (
                "bash",
                "count --all \"$x\" | wc -l",
                "<ex count> <at --all> <st \"><va $x><st \"> <kw |> <fu wc> <at -l>",
            ),
            (
                "haskell",
                "f :: Int -> [b]",
                "<ot f ::> <dt Int> <ot ->> [b]",
            ),
            (
                "json",
                "{\"a\": 1.5}",
                "<fu {><dt \"a\"><fu :> <fl 1.5><fu }>",
            ),
        ] {
            assert_eq!(classes(language, source), expected);
        }
    }

    #[test]
    fn unfinished_code_keeps_every_byte() {
        for language in ["python", "bash", "haskell", "json"] {
            for source in [
                "",
                "'",
                "\"",
                "'''",
                "f'{",
                "f'{f'{",
                "$(",
                "${",
                "`",
                "<<",
                "<<E",
                "{-",
                "\\",
                "é\u{0}\"é",
                "$((",
                "r'[",
                "\"\\",
                "case x in",
                "0x",
                "1e",
                "@",
                "'\\",
                "--",
                "{-#",
                "`a",
                "%(",
                "${a[",
                "[[",
                "((",
                "for ((",
            ] {
                classes(language, source);
            }
            classes(language, &"$(".repeat(5000));
            classes(language, &"\"$(".repeat(5000));
            classes(language, &"f'{".repeat(5000));
            classes(language, &"{-".repeat(5000));
        }
    }
}
