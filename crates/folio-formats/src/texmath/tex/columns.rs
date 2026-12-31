//! The columns of an `array`, read as Pandoc 3.14 does.
use super::mistake::Mistake;
use super::{ColumnAlignment, MAX_DEPTH, Parsed, Parser, after_space};

const COLUMNS: &str = r#"letter, "|", "@", "!", ">", "<", "*""#;
/// More columns than this are centered.
const MAX_COLUMNS: usize = 10_000;

impl Parser {
    /// The columns up to the brace that ends them, after the one before them.
    pub(super) fn columns(&mut self) -> Parsed<Vec<ColumnAlignment>> {
        if self.depth >= MAX_DEPTH {
            return Err("TeX columns exceed the nesting limit".into());
        }
        self.depth += 1;
        let start = self.position;
        let first = after_space(&self.input, start);
        let mut columns = Vec::new();
        loop {
            self.position = after_space(&self.input, self.position);
            let at = self.position;
            let next = self.next();
            match next {
                Some('}') => break,
                Some('|') => {}
                Some('l') => columns.push(ColumnAlignment::Left),
                Some('c') => columns.push(ColumnAlignment::Center),
                Some('r') => columns.push(ColumnAlignment::Right),
                // A paragraph with its width.
                Some('p' | 'm' | 'b') => {
                    columns.push(if self.skip_group() {
                        ColumnAlignment::Left
                    } else {
                        ColumnAlignment::Center
                    });
                }
                Some(letter) if letter.is_alphabetic() => columns.push(ColumnAlignment::Center),
                Some('@' | '!') => {
                    self.column_brace()?;
                    self.braced()?;
                }
                Some('>' | '<') => {
                    self.column_brace()?;
                    self.position -= 1;
                    if !self.skip_group() {
                        let expected = r#""}" or "{""#.to_owned();
                        return Err(Mistake::next(self.input.len(), expected));
                    }
                }
                Some('*') => {
                    let count = self.column_count()?;
                    let repeated = self.columns()?;
                    for _ in 0..count {
                        if repeated.is_empty() || columns.len() + repeated.len() > MAX_COLUMNS {
                            break;
                        }
                        columns.extend_from_slice(&repeated);
                    }
                }
                _ => {
                    let expected = if at > first {
                        format!(r#"{COLUMNS}, white space or "}}""#)
                    } else if first > start {
                        format!(r#"space, {COLUMNS}, white space or "}}""#)
                    } else {
                        format!(r#"white space, {COLUMNS} or "}}""#)
                    };
                    return Err(Mistake::next(at, expected));
                }
            }
        }
        self.depth -= 1;
        Ok(columns)
    }

    /// The brace that must follow a mark at once.
    fn column_brace(&mut self) -> Parsed<()> {
        if self.eat('{') {
            Ok(())
        } else {
            Err(Mistake::next(self.position, r#""{""#.to_owned()))
        }
    }

    /// Skip a group at the cursor, whatever is in it. A backslash hides no
    /// brace here.
    fn skip_group(&mut self) -> bool {
        if self.peek() != Some('{') {
            return false;
        }
        let mut depth = 0usize;
        for (index, character) in self.input[self.position..].iter().enumerate() {
            match character {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                self.position += index + 1;
                return true;
            }
        }
        false
    }

    /// How often the columns after a `*` stand there, up to their brace.
    fn column_count(&mut self) -> Parsed<usize> {
        self.column_brace()?;
        let start = self.position;
        self.position = after_space(&self.input, start);
        let first = self.position;
        let mut count = 0usize;
        while let Some(digit) = self.peek().and_then(|next| next.to_digit(10)) {
            count = count.saturating_mul(10).saturating_add(digit as usize);
            self.position += 1;
        }
        let end = self.position;
        if end == first {
            let space = if first == start {
                "white space"
            } else {
                "space"
            };
            return Err(Mistake::next(end, format!("{space} or digit")));
        }
        self.position = after_space(&self.input, end);
        if !self.eat('}') {
            let expected = if self.position == end {
                r#"digit, white space or "}""#
            } else {
                r#"space or "}""#
            };
            return Err(Mistake::next(self.position, expected.to_owned()));
        }
        self.skip_ignored();
        if !self.eat('{') {
            return Err(self.missing_group());
        }
        Ok(count)
    }
}
