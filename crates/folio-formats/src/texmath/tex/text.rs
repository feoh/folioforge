//! The argument of `\text` and its kind.
use super::super::text_commands;
use super::mistake::Mistake;
use super::{End, Expr, MAX_DEPTH, Parsed, Parser, Style, after_space};

/// Text as it is read, with the groups around the cursor.
struct Text {
    style: Style,
    /// The parts of each open group, the outermost first.
    groups: Vec<Vec<Expr>>,
    /// The words since the last part.
    words: String,
    /// Where the name of a command that starts the words ends, where the space
    /// after it ends, and whether the name is a word.
    first_command: Option<(usize, usize, bool)>,
}

impl Text {
    fn new(style: Style) -> Self {
        Self {
            style,
            groups: vec![Vec::new()],
            words: String::new(),
            first_command: None,
        }
    }

    fn end_words(&mut self) {
        if !self.words.is_empty() {
            let words = Expr::Text(self.style, std::mem::take(&mut self.words));
            self.push(words);
        }
    }

    fn push(&mut self, part: Expr) {
        if let Some(group) = self.groups.last_mut() {
            group.push(part);
        }
    }

    /// End the innermost group. The outermost one is returned.
    fn close(&mut self) -> Option<Expr> {
        self.end_words();
        let group = self.groups.pop()?;
        if self.groups.is_empty() {
            return Some(if group.is_empty() {
                Expr::Text(self.style, String::new())
            } else {
                Expr::from_sequence(group)
            });
        }
        self.push(Expr::from_sequence(group));
        None
    }
}

impl Parser {
    /// The argument of `\text`. It is read in place, with the formulas in it, so
    /// that a macro in one of them moves what follows along.
    pub(super) fn text(&mut self, style: Style) -> Parsed<Expr> {
        self.skip_space();
        let start = self.position + 1;
        let mut text = Text::new(style);
        match self.peek() {
            Some('{') => self.position = start,
            // One character needs no braces, and stands for itself.
            Some(character)
                if character.is_alphanumeric()
                    || character.is_ascii_punctuation()
                        && !matches!(character, '%' | '\\' | '}') =>
            {
                self.position = start;
                return Ok(Expr::Text(style, character.to_string()));
            }
            // Neither does one command of text.
            Some('\\') => {
                self.position = start;
                if matches!(self.peek(), None | Some('(' | '[')) {
                    return Err(self.unknown_in_text(start, false));
                }
                self.text_command(&mut text, false)?;
                return Ok(text.close().unwrap_or(Expr::Group(Vec::new())));
            }
            _ => return Err(self.missing_brace()),
        }
        loop {
            let Some(character) = self.next() else {
                return Err(self.unclosed(&text));
            };
            match character {
                '$' => {
                    text.end_words();
                    text.push(self.formula_in_text(End::Dollar)?);
                }
                '\\' => match self.peek() {
                    Some(mark @ ('(' | '[')) => {
                        self.position += 1;
                        text.end_words();
                        text.push(self.formula_in_text(if mark == '(' {
                            End::Parenthesis
                        } else {
                            End::SquareBracket
                        })?);
                    }
                    _ => self.text_command(&mut text, true)?,
                },
                '-' if self.input[self.position..].starts_with(&['-', '-']) => {
                    text.words.push('—');
                    self.position += 2;
                }
                '-' if self.eat('-') => text.words.push('–'),
                '`' if self.eat('`') => text.words.push('“'),
                '\'' if self.eat('\'') => text.words.push('”'),
                '{' => {
                    if self.depth + text.groups.len() >= MAX_DEPTH {
                        return Err("TeX text exceeds the nesting limit".into());
                    }
                    text.end_words();
                    text.groups.push(Vec::new());
                }
                '}' => {
                    if let Some(text) = text.close() {
                        return Ok(text);
                    }
                }
                character if character.is_whitespace() => {
                    if !text.words.ends_with(' ') {
                        text.words.push(' ');
                    }
                }
                character => text.words.push(text_character(character)),
            }
        }
    }

    /// The formula after a `$` or the like in a text, with what ends it.
    fn formula_in_text(&mut self, end: End) -> Parsed<Expr> {
        let is_space = |next: char| next.is_whitespace() || next == '%';
        if self.is_strict && self.peek().is_some_and(is_space) {
            return Err(self.unexpected_in(end, Default::default()));
        }
        let command = std::mem::take(&mut self.command);
        let was_in_text = std::mem::replace(&mut self.in_text, true);
        let ended_with_command =
            std::mem::replace(&mut self.ends_with_command, end.command().is_some());
        self.depth += 1;
        let sequence = self.sequence(end);
        self.in_text = was_in_text;
        self.ends_with_command = ended_with_command;
        let sequence = sequence?;
        self.depth -= 1;
        self.command = command;
        let is_closed = match end {
            End::Parenthesis => self.eat_command(")"),
            End::SquareBracket => self.eat_command("]"),
            _ => self.eat('$'),
        };
        if !is_closed {
            return Err(self.unexpected_in(end, self.before_end));
        }
        Ok(Expr::from_sequence(sequence))
    }

    fn unclosed(&self, text: &Text) -> Mistake {
        let end = self.input.len();
        let first =
            text.first_command
                .filter(|(_, last, _)| *last == end)
                .map(|(name_end, _, is_word)| match (name_end == end, is_word) {
                    (true, true) => "letter, white space",
                    (true, false) => "white space",
                    (false, _) => "space",
                });
        self.unclosed_text(first, !text.words.is_empty())
    }

    /// The character after a backquote, which stands after `\char`.
    pub(super) fn named_character(&mut self, name_end: usize) -> Parsed<char> {
        self.position = after_space(&self.input, name_end);
        if !self.eat('`') {
            return Err(self.missing_character(name_end));
        }
        self.next()
            .ok_or_else(|| Mistake::next(self.input.len(), None))
    }

    /// Skip the braces that only end the name of a command.
    fn skip_empty_group(&mut self) {
        if self.input[self.position..].starts_with(&['{', '}']) {
            self.position += 2;
        }
    }

    /// What a command in a text stands for, after its backslash.
    fn text_command(&mut self, text: &mut Text, is_in_braces: bool) -> Parsed<()> {
        let start = self.position;
        let name: String = match self.peek() {
            Some(mark @ (',' | ';' | ':' | '>' | '!')) => {
                text.end_words();
                text.push(Expr::Space(match mark {
                    ',' => 167,
                    ';' => 278,
                    '!' => -167,
                    _ => 222,
                }));
                self.position += 1;
                return Ok(());
            }
            Some(mark) if !mark.is_ascii_alphabetic() => mark.to_string(),
            _ => self.input[start..]
                .iter()
                .take_while(|character| character.is_ascii_alphabetic())
                .collect(),
        };
        let name_end = start + name.chars().count();
        self.position = after_space(&self.input, name_end);
        if text.words.is_empty() {
            let is_word = name.starts_with(|first: char| first.is_ascii_alphabetic());
            text.first_command = Some((name_end, self.position, is_word));
        }
        if matches!(name.as_str(), "_" | "&" | "%" | "$" | "#" | "{" | "}" | " ") {
            text.words.push_str(&name);
            self.skip_empty_group();
        } else if let Some(letter) = text_commands::letter(&name) {
            text.words.push_str(letter);
            self.skip_empty_group();
        } else if text_commands::is_accent(&name) {
            let braced = (self.peek() == Some('{')).then(|| {
                let base = after_space(&self.input, self.position + 1);
                let is_empty = self.input.get(base) == Some(&'}');
                let close = after_space(&self.input, base + usize::from(!is_empty));
                (
                    (!is_empty).then(|| self.input.get(base).copied()).flatten(),
                    close,
                )
            });
            match braced {
                Some((base, close)) if self.input.get(close) == Some(&'}') => {
                    self.position = close + 1;
                    match base {
                        Some(base) => text.words.push_str(&text_commands::accented(&name, base)),
                        None => text.words.push_str(&name),
                    }
                }
                _ => match self.next() {
                    Some(base) => text.words.push_str(&text_commands::accented(&name, base)),
                    None if is_in_braces => return Err(self.unclosed(text)),
                    // Outside braces the accent stands for itself.
                    None => text.words.push_str(&name),
                },
            }
        } else if name == "char" {
            text.words.push(self.named_character(name_end)?);
        } else {
            return Err(self.unknown_in_text(start, is_in_braces));
        }
        Ok(())
    }
}

/// What a character of a text stands for.
fn text_character(character: char) -> char {
    match character {
        '`' => '‘',
        '\'' => '’',
        '~' => '\u{a0}',
        _ => character,
    }
}
