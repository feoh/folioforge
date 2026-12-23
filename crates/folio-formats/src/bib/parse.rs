//! BibTeX source grammar: entries, `@string` macros, `@comment` and
//! `@preamble`, as the Pandoc 3.14 reference parses them.
//!
//! Text outside entries is skipped, and `%` starts a comment that runs to the
//! end of the line both there and between the tokens of an entry. Only braces
//! delimit entries. Field names and macro names are case-insensitive, an
//! undefined macro stands for its own (lowercased) name, and a repeated field
//! keeps its last value.

use std::collections::BTreeMap;
use std::fmt;

/// Limit for text copied from `@string` definitions, which can double at each
/// definition.
const MAX_EXPANDED_BYTES: usize = 16 * 1024 * 1024;

/// One entry before its fields are interpreted.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    /// The lowercased entry type, such as `article`.
    pub entry_type: String,
    pub id: String,
    /// Raw field values keyed by lowercased field name.
    pub fields: BTreeMap<String, String>,
}

/// A syntax error at a 1-based line and column.
#[derive(Debug, PartialEq)]
pub(super) struct ParseError {
    line: usize,
    column: usize,
    /// `None` at the end of the input.
    unexpected: Option<char>,
    /// The input is well formed, but its `@string` values grow too large.
    too_large: bool,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Error at (line {}, column {}):", self.line, self.column)?;
        if self.too_large {
            return write!(
                f,
                "@string values exceed the {MAX_EXPANDED_BYTES} byte limit"
            );
        }
        match self.unexpected {
            None => write!(f, "unexpected end of input"),
            Some(c) => write!(f, "unexpected '{}'", haskell_char(c)),
        }
    }
}

/// A character as Haskell's `show` writes it between quotes.
fn haskell_char(c: char) -> String {
    const CONTROL: [&str; 32] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "a", "b", "t", "n", "v", "f", "r", "SO",
        "SI", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC",
        "FS", "GS", "RS", "US",
    ];
    match c {
        '\\' => "\\\\".into(),
        '\'' => "\\'".into(),
        ' '..='~' => c.to_string(),
        '\u{7f}' => "\\DEL".into(),
        c if (c as u32) < 32 => format!("\\{}", CONTROL[c as usize]),
        c => format!("\\{}", c as u32),
    }
}

/// Parse every entry in `source`, in input order.
pub(super) fn parse(source: &str) -> Result<Vec<Item>, ParseError> {
    let mut parser = Parser {
        chars: source.chars().collect(),
        pos: 0,
        strings: BTreeMap::new(),
        expanded: 0,
    };
    let mut items = Vec::new();
    loop {
        parser.skip_non_entries();
        if parser.at_end() {
            return Ok(items);
        }
        items.push(parser.item()?);
    }
}

type Step<T> = Result<T, ParseError>;

struct Parser {
    chars: Vec<char>,
    pos: usize,
    strings: BTreeMap<String, String>,
    /// Bytes copied from `@string` definitions so far.
    expanded: usize,
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '+')
}

fn is_key_char(c: char) -> bool {
    !c.is_whitespace() && !"\"#%,<>\\^{|}~".contains(c)
}

fn resolve_alias(name: String) -> String {
    match name.as_str() {
        "archiveprefix" => "eprinttype".into(),
        "primaryclass" => "eprintclass".into(),
        _ => name,
    }
}

impl Parser {
    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn error(&self) -> ParseError {
        let before = &self.chars[..self.pos.min(self.chars.len())];
        let line = 1 + before.iter().filter(|&&c| c == '\n').count();
        let column = 1 + before.iter().rev().take_while(|&&c| c != '\n').count();
        ParseError {
            line,
            column,
            unexpected: self.peek(),
            too_large: self.expanded > MAX_EXPANDED_BYTES,
        }
    }

    fn expect(&mut self, expected: char) -> Step<()> {
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error())
        }
    }

    fn skip_comment(&mut self) {
        while let Some(c) = self.peek() {
            if c == '\n' {
                break;
            }
            self.pos += 1;
        }
    }

    /// Whitespace and `%` comments.
    fn spaces(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += 1;
            } else if c == '%' {
                self.skip_comment();
            } else {
                break;
            }
        }
    }

    /// Skip text, comments, `@comment`, `@preamble` and `@string` blocks.
    fn skip_non_entries(&mut self) {
        loop {
            match self.peek() {
                None => return,
                Some('%') => self.skip_comment(),
                Some('@') => {
                    if !self.special_block() {
                        return;
                    }
                }
                Some(_) => self.pos += 1,
            }
        }
    }

    /// Consume one `@comment`, `@preamble` or `@string` block; on failure
    /// restore the position so that the text is read as an entry instead.
    fn special_block(&mut self) -> bool {
        let start = self.pos;
        let parsed = if self.keyword("@comment") || self.keyword("@preamble") {
            self.spaces();
            self.braced().is_ok()
        } else if self.keyword("@string") {
            self.string_definition().is_ok()
        } else {
            false
        };
        if !parsed {
            self.pos = start;
        }
        parsed
    }

    fn keyword(&mut self, keyword: &str) -> bool {
        let length = keyword.chars().count();
        let Some(candidate) = self.chars.get(self.pos..self.pos + length) else {
            return false;
        };
        let matches = candidate
            .iter()
            .zip(keyword.chars())
            .all(|(&c, k)| c.to_ascii_lowercase() == k);
        if matches {
            self.pos += length;
        }
        matches
    }

    fn string_definition(&mut self) -> Step<()> {
        self.spaces();
        self.expect('{')?;
        self.spaces();
        let (name, value) = self.field()?;
        self.expect('}')?;
        self.strings.insert(name, value);
        Ok(())
    }

    fn item(&mut self) -> Step<Item> {
        self.expect('@')?;
        let start = self.pos;
        while self.peek().is_some_and(char::is_alphabetic) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error());
        }
        let entry_type: String = self.chars[start..self.pos].iter().collect();
        self.spaces();
        self.expect('{')?;
        self.spaces();
        let start = self.pos;
        while self.peek().is_some_and(is_key_char) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error());
        }
        let id = self.chars[start..self.pos].iter().collect();
        self.spaces();
        self.expect(',')?;
        self.spaces();
        let mut fields = BTreeMap::new();
        while self.peek().is_some_and(is_name_char) {
            let (name, value) = self.field()?;
            fields.insert(name, value);
            if self.peek() != Some(',') {
                break;
            }
            self.pos += 1;
            self.spaces();
        }
        self.spaces();
        self.expect('}')?;
        Ok(Item {
            entry_type: entry_type.to_lowercase(),
            id,
            fields,
        })
    }

    fn name(&mut self) -> Step<String> {
        let start = self.pos;
        while self.peek().is_some_and(is_name_char) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error());
        }
        Ok(self.chars[start..self.pos]
            .iter()
            .collect::<String>()
            .to_lowercase())
    }

    /// `name = piece # piece …`, followed by optional spaces. The value may
    /// be empty (`name = ,`), but `#` must be followed by a piece.
    fn field(&mut self) -> Step<(String, String)> {
        let name = resolve_alias(self.name()?);
        self.spaces();
        self.expect('=')?;
        self.spaces();
        let starts_piece = self
            .peek()
            .is_some_and(|c| c == '{' || c == '"' || is_name_char(c));
        if !starts_piece {
            return Ok((name, String::new()));
        }
        let mut value = self.piece()?;
        loop {
            let before = self.pos;
            self.spaces();
            if self.peek() != Some('#') {
                self.pos = before;
                break;
            }
            self.pos += 1;
            self.spaces();
            value.push_str(&self.piece()?);
        }
        self.spaces();
        Ok((name, value))
    }

    fn piece(&mut self) -> Step<String> {
        match self.peek() {
            Some('{') => self.braced(),
            Some('"') => self.quoted(),
            Some(c) if is_name_char(c) => {
                let name = self.name()?;
                let Some(value) = self.strings.get(&name) else {
                    return Ok(name);
                };
                self.expanded = self.expanded.saturating_add(value.len());
                if self.expanded > MAX_EXPANDED_BYTES {
                    return Err(self.error());
                }
                Ok(value.clone())
            }
            _ => Err(self.error()),
        }
    }

    /// A brace-delimited value; inner braces and backslash escapes are kept.
    fn braced(&mut self) -> Step<String> {
        self.expect('{')?;
        let mut value = String::new();
        let mut depth = 0usize;
        loop {
            match self.peek() {
                None => return Err(self.error()),
                Some('}') if depth == 0 => {
                    self.pos += 1;
                    return Ok(value);
                }
                Some(c) => {
                    self.pos += 1;
                    value.push(c);
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        '\\' => {
                            let Some(next) = self.peek() else {
                                return Err(self.error());
                            };
                            self.pos += 1;
                            value.push(next);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// A quote-delimited value; braced groups may contain `"`.
    fn quoted(&mut self) -> Step<String> {
        self.expect('"')?;
        let mut value = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error()),
                Some('"') => {
                    self.pos += 1;
                    return Ok(value);
                }
                Some('{') => {
                    let inner = self.braced()?;
                    value.push('{');
                    value.push_str(&inner);
                    value.push('}');
                }
                Some('\\') => {
                    self.pos += 1;
                    value.push('\\');
                    let Some(next) = self.peek() else {
                        return Err(self.error());
                    };
                    self.pos += 1;
                    value.push(next);
                }
                Some(c) => {
                    self.pos += 1;
                    value.push(c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macros_concatenate_and_undefined_names_stay_lowercased() {
        let items =
            parse("@string{Foo = \"Foo\"}\n@misc{a, title = FOO # \" \" # {B{a}r} # Jan}\n")
                .unwrap();
        assert_eq!(items[0].fields["title"], "Foo B{a}rjan");
    }

    #[test]
    fn errors_report_the_reference_position() {
        let error = parse("@misc{a title=b}\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Error at (line 1, column 9):\nunexpected 't'"
        );
        let error = parse("@misc{a, title={x\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Error at (line 2, column 1):\nunexpected end of input"
        );
    }

    #[test]
    fn comment_blocks_fall_back_to_entries_when_unbraced() {
        assert!(parse("@commentary{k, title={x}}\n").unwrap()[0].entry_type == "commentary");
        assert!(parse("@comment junk\n").is_err());
    }

    #[test]
    fn doubling_string_definitions_stop_at_a_limit() {
        let mut source = String::from("@string{a0 = \"xxxxxxxxxxxxxxxx\"}\n");
        for step in 1..40 {
            let before = step - 1;
            source.push_str(&format!("@string{{a{step} = a{before} # a{before}}}\n"));
        }
        source.push_str("@misc{k, title = a39}\n");
        let error = parse(&source).unwrap_err().to_string();
        assert!(error.contains("byte limit"), "{error}");
    }
}
